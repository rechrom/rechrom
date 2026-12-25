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
import android.view.*
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import java.util.TimeZone
import java.util.concurrent.atomic.AtomicBoolean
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
    private val wantsFrame = AtomicBoolean(false)
    @Volatile private var framePosted = false
    private var framePeriod = 0L
    private var lastMetrics: IntArray? = null
    private var editing = false
    private var restartEditor = false
    private var sequence = 0L
    private var pendingEdit = 0L
    private val editor = Editor(this)
    private var sample = FloatArray(16 * 7)
    private var sampleAges = LongArray(16)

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
        if (timeline != null) timeline.remove() else frames.removeFrameCallback(frame)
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
            // ui/gfx/android/view_configuration.cc:98-108. Convert Android
            // physical pixels once for the shared DIP gesture tracker.
            val gesture = ViewConfiguration.get(activity)
            scene = nativeCreate(activity.filesDir.resolve("profile").absolutePath,
                config.locales[0].toLanguageTag(), TimeZone.getDefault().id, Build.VERSION.RELEASE,
                config.smallestScreenWidthDp >= 600, fingers,
                (gesture.scaledTouchSlop / density).toInt(),
                (gesture.scaledMinimumFlingVelocity / density).toInt(),
                (gesture.scaledMaximumFlingVelocity / density).toInt(), metrics)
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
    // components/viz/service/frame_sinks/external_begin_frame_source_android.cc:
    // 169-202,312-324,386-407. Keep the system preferred presentation time
    // separate from the callback period. Older releases expose only the latter.
    @android.annotation.TargetApi(33)
    private inner class Timeline : Choreographer.VsyncCallback {
        fun post() = frames.postVsyncCallback(this)
        fun remove() = frames.removeVsyncCallback(this)
        override fun onVsync(data: Choreographer.FrameData) {
            onFrame(data.frameTimeNanos, data.preferredFrameTimeline.expectedPresentationTimeNanos)
        }
    }
    private val timeline = if (Build.VERSION.SDK_INT >= 33) Timeline() else null
    private val frame = Choreographer.FrameCallback { time -> onFrame(time, time + framePeriod) }
    private fun onFrame(time: Long, target: Long) {
        framePosted = false
        if (!active || !wantsFrame.getAndSet(false)) return
        // Reserve the next pulse before delivering this one. When demand
        // stops, the pending callback retires without sending an extra tick.
        postFrame()
        val untilDisplay = (target - time).takeIf { it > 0 } ?: framePeriod
        nativeTick(scene, (System.nanoTime() - time).coerceAtLeast(0L), framePeriod, untilDisplay)
    }
    private fun armFrame() {
        if (active && wantsFrame.get()) postFrame()
    }
    private fun postFrame() {
        if (!framePosted) {
            framePosted = true
            if (timeline != null) timeline.post() else frames.postFrameCallback(frame)
        }
    }
    fun wake() { ui.post(pump) }
    fun requestFrame() {
        // Publish demand before the Looper can fire an already armed pulse.
        if (!wantsFrame.getAndSet(true) && !framePosted) ui.post { armFrame() }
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
            nativeTouch(scene, MotionEvent.ACTION_CANCEL, 0, event.deviceId, sampleAges, sample, 0, 0)
            return true
        }
        // ui/events/android/motion_event_android.cc:136-145,449-479.
        // A MotionEvent has one disposition even if the OS batched several moves.
        val history = if (event.actionMasked == MotionEvent.ACTION_MOVE) event.historySize else 0
        val rows = history + 1
        val size = rows * count * 7
        if (sample.size < size) sample = FloatArray(size)
        if (sampleAges.size < rows) sampleAges = LongArray(rows)
        val density = resources.displayMetrics.density
        for (row in 0..history) {
            val latest = row == history
            sampleAges[row] = if (Build.VERSION.SDK_INT >= 34) {
                if (latest) event.eventTimeNanos else event.getHistoricalEventTimeNanos(row)
            } else {
                (if (latest) event.eventTime else event.getHistoricalEventTime(row)) * 1_000_000L
            }
            for (i in 0 until count) {
                val j = (row * count + i) * 7
                sample[j] = event.getPointerId(i).toFloat()
                sample[j + 1] = (if (latest) event.getX(i) else event.getHistoricalX(i, row)) / density
                sample[j + 2] = (if (latest) event.getY(i) else event.getHistoricalY(i, row)) / density
                sample[j + 3] = if (latest) event.getPressure(i) else event.getHistoricalPressure(i, row)
                sample[j + 4] = (if (latest) event.getTouchMinor(i) else event.getHistoricalTouchMinor(i, row)) / (2 * density)
                sample[j + 5] = (if (latest) event.getTouchMajor(i) else event.getHistoricalTouchMajor(i, row)) / (2 * density)
                sample[j + 6] = if (event.getToolType(i) == MotionEvent.TOOL_TYPE_STYLUS) 1f else 0f
            }
        }
        val now = System.nanoTime()
        for (row in 0..history) sampleAges[row] = (now - sampleAges[row]).coerceAtLeast(0)
        nativeTouch(scene, event.actionMasked, event.actionIndex, event.deviceId, sampleAges, sample, count, rows)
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
        tablet: Boolean, points: Int, touchSlop: Int, minFling: Int, maxFling: Int,
        metrics: IntArray): Long
    private external fun nativeSurface(scene: Long, surface: Surface, metrics: IntArray, resume: Boolean)
    private external fun nativeSuspend(scene: Long)
    private external fun nativeFocus(scene: Long, focus: Boolean)
    private external fun nativeRedraw(scene: Long)
    private external fun nativePump(scene: Long)
    private external fun nativeDeadline(scene: Long)
    private external fun nativeOpen(scene: Long, url: String)
    private external fun nativeBack(scene: Long)
    private external fun nativeTick(scene: Long, age: Long, period: Long, untilDisplay: Long)
    private external fun nativeTouch(scene: Long, action: Int, index: Int, device: Int, ages: LongArray,
        samples: FloatArray, count: Int, rows: Int)
    private external fun nativeKey(scene: Long, key: String, flags: Int, code: Int, down: Boolean, repeat: Boolean)
    private external fun nativeText(scene: Long, kind: Int, sequence: Long, value: String, start: Int, end: Int)
    private external fun nativeDestroy(scene: Long)
}
