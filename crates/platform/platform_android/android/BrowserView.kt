package org.rechrom.platform

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.pm.PackageManager
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.*
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import java.util.TimeZone
import kotlin.math.roundToInt
import kotlin.math.roundToLong

// The SurfaceView displays both browser controls and the web page. Only
// Android system UI and input services live outside that surface.
class BrowserView(private val activity: Activity) : FrameLayout(activity),
        SurfaceHolder.Callback2, DisplayManager.DisplayListener {
    companion object {
        init { System.loadLibrary("rechrom") }
    }

    private val ui = Handler(Looper.getMainLooper())
    private val frames = Choreographer.getInstance()
    private val displays = activity.getSystemService(DisplayManager::class.java)
    private val ime = activity.getSystemService(InputMethodManager::class.java)
    private val clipboard = activity.getSystemService(ClipboardManager::class.java)
    private val output = SurfaceView(activity)
    private var scene = 0L
    private var resumed = false
    private var ready = false
    private var pendingUrl: String? = null
    private var active = false
    private var destroyed = false
    private var wantsFrame = false
    private var framePosted = false
    private var framePeriod = 0L
    private var lastMetrics: IntArray? = null
    private var editing = false
    private var restartEditor = false
    private var sequence = 0L
    private var pendingEdit = 0L
    private val editor = Editor(this)
    private val sample = FloatArray(16 * 7)

    init {
        isFocusableInTouchMode = true
        output.holder.setFormat(PixelFormat.RGBA_8888)
        output.holder.addCallback(this)
        output.setOnTouchListener { _, event -> touch(event) }
        addView(output, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        setOnApplyWindowInsetsListener { _, insets ->
            val safe = insets.getInsets(WindowInsets.Type.systemBars() or
                WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
            // Resize the actual surface. A fixed-size buffer would be scaled
            // vertically by SurfaceFlinger while the IME is visible.
            setPadding(safe.left, safe.top, safe.right, safe.bottom)
            insets
        }
        output.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> syncSurface() }
    }

    fun resume() {
        resumed = true
        displays.registerDisplayListener(this, ui)
        requestApplyInsets()
        requestFocus()
        syncSurface()
    }

    fun pause() {
        resumed = false
        displays.unregisterDisplayListener(this)
        suspendSurface()
    }

    fun destroy() {
        destroyed = true
        suspendSurface()
        output.holder.removeCallback(this)
        val old = scene
        scene = 0
        if (old != 0L) nativeDestroy(old)
        ui.removeCallbacksAndMessages(null)
    }

    private fun suspendSurface() {
        frames.removeFrameCallback(frame)
        framePosted = false
        if (active) {
            active = false
            nativeSuspend(scene)
        }
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        // The first surfaceChanged callback supplies the buffer dimensions.
        ready = false
    }
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        ready = width > 0 && height > 0
        if (ready) syncSurface(true) else suspendSurface()
    }
    override fun surfaceDestroyed(holder: SurfaceHolder) {
        ready = false
        suspendSurface()
    }
    override fun surfaceRedrawNeeded(holder: SurfaceHolder) {
        if (active) nativeRedraw(scene)
    }
    override fun onDisplayAdded(id: Int) {}
    override fun onDisplayRemoved(id: Int) {}
    override fun onDisplayChanged(id: Int) {
        if (display?.displayId == id) syncSurface()
    }
    override fun onWindowFocusChanged(focus: Boolean) {
        super.onWindowFocusChanged(focus)
        if (scene != 0L) nativeFocus(scene, focus)
    }

    private fun syncSurface(force: Boolean = false) {
        if (!resumed || !ready || destroyed || !output.holder.surface.isValid) return
        val screen = display ?: return
        val rect = output.holder.surfaceFrame
        if (rect.isEmpty) return
        val density = resources.displayMetrics.density
        val location = IntArray(2)
        output.getLocationOnScreen(location)
        val bounds = activity.windowManager.maximumWindowMetrics.bounds
        val hz = screen.refreshRate.takeIf { it > 0 } ?: 60f
        framePeriod = (1_000_000_000.0 / hz).roundToLong()
        val metrics = intArrayOf(rect.width(), rect.height(), resources.displayMetrics.densityDpi,
            (location[0] / density).roundToInt(), (location[1] / density).roundToInt(),
            (bounds.width() / density).roundToInt(), (bounds.height() / density).roundToInt(),
            (hz * 1000).roundToInt(), screen.rotation * 90)
        if (active && !force && metrics.contentEquals(lastMetrics)) return
        val first = scene == 0L
        if (first) {
            val config = resources.configuration
            val features = activity.packageManager
            val fingers = when {
                features.hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN_MULTITOUCH_JAZZHAND) -> 5
                features.hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN_MULTITOUCH) -> 2
                features.hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN) -> 1
                else -> 0
            }
            scene = nativeCreate(activity.filesDir.resolve("profile").absolutePath,
                config.locales[0].toLanguageTag(), TimeZone.getDefault().id, Build.VERSION.RELEASE,
                config.smallestScreenWidthDp >= 600, fingers, metrics)
            if (scene == 0L) {
                activity.finish()
                return
            }
        }
        nativeSurface(scene, output.holder.surface, metrics, !first && !active)
        lastMetrics = metrics
        active = true
        if (first) nativeFocus(scene, hasWindowFocus())
        pendingUrl?.let { nativeOpen(scene, it) }
        pendingUrl = null
        armFrame()
    }

    // JNI may request work from a browser thread. Resolve the current scene
    // only on the owning Looper. Stale callbacks cannot dereference a freed scene.
    private val pump = Runnable { if (scene != 0L) nativePump(scene) }
    private val deadline = Runnable { if (scene != 0L) nativeDeadline(scene) }
    private val frame = Choreographer.FrameCallback { time ->
        framePosted = false
        if (active && wantsFrame) {
            wantsFrame = false
            nativeTick(scene, (System.nanoTime() - time).coerceAtLeast(0L), framePeriod)
        }
    }
    private fun armFrame() {
        if (active && wantsFrame && !framePosted) {
            framePosted = true
            frames.postFrameCallback(frame)
        }
    }
    fun wake() { ui.post(pump) }
    fun requestFrame() {
        ui.post {
            wantsFrame = true
            armFrame()
        }
    }
    fun scheduleDeadline(delay: Long) {
        ui.removeCallbacks(deadline)
        if (delay >= 0) ui.postDelayed(deadline, delay)
    }
    fun windowTitle(title: String) { activity.title = title }
    fun closeWindow() { activity.finish() }
    fun open(url: String) {
        if (active) nativeOpen(scene, url) else pendingUrl = url
    }
    fun back() {
        if (scene != 0L) nativeBack(scene) else activity.finish()
    }

    fun readClipboard(): Array<String>? {
        val item = clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0) ?: return null
        return arrayOf(item.text?.toString().orEmpty(), item.htmlText.orEmpty())
    }
    fun writeClipboard(text: String, html: String?): Boolean {
        clipboard.setPrimaryClip(if (html == null) ClipData.newPlainText(null, text)
            else ClipData.newHtmlText(null, text, html))
        return true
    }

    private fun touch(event: MotionEvent): Boolean {
        if (!active) return false
        val count = event.pointerCount
        if (count > 16 || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            nativeTouch(scene, MotionEvent.ACTION_CANCEL, 0, event.deviceId, 0, sample, 0)
            return true
        }
        val density = resources.displayMetrics.density
        for (i in 0 until count) {
            val j = i * 7
            sample[j] = event.getPointerId(i).toFloat()
            sample[j + 1] = event.getX(i) / density
            sample[j + 2] = event.getY(i) / density
            sample[j + 3] = event.getPressure(i)
            sample[j + 4] = event.getTouchMinor(i) / (2 * density)
            sample[j + 5] = event.getTouchMajor(i) / (2 * density)
            sample[j + 6] = if (event.getToolType(i) == MotionEvent.TOOL_TYPE_STYLUS) 1f else 0f
        }
        nativeTouch(scene, event.actionMasked, event.actionIndex, event.deviceId,
            (SystemClock.uptimeMillis() - event.eventTime).coerceAtLeast(0), sample, count)
        return true
    }

    override fun onCheckIsTextEditor() = editing
    override fun onCreateInputConnection(info: EditorInfo): InputConnection? =
        if (editing) editor.connect(info) else null

    fun cancelComposition() {
        // Invalidate the old InputConnection before publishing new text.
        // Restart only after the next editor's buffer and selection are ready.
        editor.reset()
        pendingEdit = 0L
        restartEditor = editing
    }

    fun editable(ack: Long, value: String?, start: Int, end: Int, markedStart: Int, markedEnd: Int) {
        // A late preedit reply must not replace a just-committed candidate.
        // Text and updateSelection always describe the same acknowledged edit.
        if (value != null && pendingEdit != 0L && ack != pendingEdit) return
        pendingEdit = 0L
        val wasEditing = editing
        val restart = restartEditor
        restartEditor = false
        editing = value != null
        if (value != null) {
            editor.update(value, start, end, markedStart, markedEnd)
            if (!wasEditing || restart) {
                requestFocus()
                ime.restartInput(this)
                ime.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
            }
            ime.updateSelection(this, start, end, markedStart, markedEnd)
        } else if (wasEditing) {
            editor.reset()
            ime.hideSoftInputFromWindow(windowToken, 0)
            ime.restartInput(this)
        }
    }
    @Suppress("DEPRECATION")
    fun caret(x: Double, y: Double, width: Double, height: Double) {
        val d = resources.displayMetrics.density
        ime.updateCursor(this, paddingLeft + (x * d).roundToInt(), paddingTop + (y * d).roundToInt(),
            paddingLeft + ((x + width) * d).roundToInt(), paddingTop + ((y + height) * d).roundToInt())
    }
    fun text(kind: Int, value: String, start: Int = 0, end: Int = 0) {
        if (scene == 0L || !editing) return
        pendingEdit = ++sequence
        nativeText(scene, kind, pendingEdit, value, start, end)
    }
    fun key(name: String, flags: Int = 0) {
        if (scene == 0L) return
        nativeKey(scene, name, flags, 0, true, false)
        nativeKey(scene, name, flags, 0, false, false)
    }
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (!active || (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP)) return super.dispatchKeyEvent(event)
        val name = when (event.keyCode) {
            KeyEvent.KEYCODE_DEL -> "Backspace"
            KeyEvent.KEYCODE_FORWARD_DEL -> "Delete"
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "Enter"
            KeyEvent.KEYCODE_ESCAPE -> "Escape"
            KeyEvent.KEYCODE_TAB -> "Tab"
            KeyEvent.KEYCODE_DPAD_LEFT -> "ArrowLeft"
            KeyEvent.KEYCODE_DPAD_RIGHT -> "ArrowRight"
            KeyEvent.KEYCODE_DPAD_UP -> "ArrowUp"
            KeyEvent.KEYCODE_DPAD_DOWN -> "ArrowDown"
            KeyEvent.KEYCODE_MOVE_HOME -> "Home"
            KeyEvent.KEYCODE_MOVE_END -> "End"
            else -> {
                val code = event.getUnicodeChar(event.metaState and KeyEvent.META_SHIFT_MASK)
                if (code <= 0 || !Character.isValidCodePoint(code)) return super.dispatchKeyEvent(event)
                String(Character.toChars(code))
            }
        }
        val flags = (if (event.isShiftPressed) 1 else 0) or (if (event.isCtrlPressed) 2 else 0) or
            (if (event.isAltPressed) 4 else 0) or (if (event.isMetaPressed) 8 else 0) or
            (if (event.isCapsLockOn) 16 else 0)
        nativeKey(scene, name, flags, event.scanCode, event.action == KeyEvent.ACTION_DOWN, event.repeatCount != 0)
        return true
    }

    private external fun nativeCreate(profile: String, locale: String, zone: String, version: String,
        tablet: Boolean, points: Int, metrics: IntArray): Long
    private external fun nativeSurface(scene: Long, surface: Surface, metrics: IntArray, resume: Boolean)
    private external fun nativeSuspend(scene: Long)
    private external fun nativeFocus(scene: Long, focus: Boolean)
    private external fun nativeRedraw(scene: Long)
    private external fun nativePump(scene: Long)
    private external fun nativeDeadline(scene: Long)
    private external fun nativeOpen(scene: Long, url: String)
    private external fun nativeBack(scene: Long)
    private external fun nativeTick(scene: Long, age: Long, period: Long)
    private external fun nativeTouch(scene: Long, action: Int, index: Int, device: Int, age: Long,
        samples: FloatArray, count: Int)
    private external fun nativeKey(scene: Long, key: String, flags: Int, code: Int, down: Boolean, repeat: Boolean)
    private external fun nativeText(scene: Long, kind: Int, sequence: Long, value: String, start: Int, end: Int)
    private external fun nativeDestroy(scene: Long)
}
