package org.rechrom.platform

import android.text.Editable
import android.text.InputType
import android.text.Selection
import android.text.SpannableStringBuilder
import android.view.KeyEvent
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection

// Matches rc_android_text in text_input.rs.
private const val COMMIT_TEXT = 0
private const val SET_COMPOSITION = 1
private const val FINISH_COMPOSITION = 2

// A UTF-16 mirror for queries made synchronously by the Android IME. Blink
// owns the editable element, its selection and the committed document text.
internal class Editor(private val view: BrowserView) {
    private val buffer = SpannableStringBuilder()
    private var connection: Connection? = null
    private var composing = false

    fun reset() {
        connection = null
        composing = false
        buffer.clear()
        buffer.clearSpans()
    }

    fun update(text: String, start: Int, end: Int, markedStart: Int, markedEnd: Int) {
        if (buffer.toString() != text) buffer.replace(0, buffer.length, text)
        Selection.setSelection(buffer, start.coerceIn(0, text.length), end.coerceIn(0, text.length))
        composing = markedStart >= 0 && markedEnd > markedStart && markedEnd <= text.length
        if (composing) {
            connection?.setComposingRegion(markedStart, markedEnd)
        } else BaseInputConnection.removeComposingSpans(buffer)
    }

    fun connect(info: EditorInfo): InputConnection {
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        info.imeOptions = EditorInfo.IME_ACTION_GO or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        info.initialSelStart = Selection.getSelectionStart(buffer)
        info.initialSelEnd = Selection.getSelectionEnd(buffer)
        return Connection().also { connection = it }
    }

    private inner class Connection : BaseInputConnection(view, true) {
        override fun getEditable(): Editable = buffer

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            if (connection !== this) return false
            if (text.isEmpty()) return commitText(text, newCursorPosition)
            super.setComposingText(text, newCursorPosition)
            composing = true
            val cursor = (Selection.getSelectionEnd(buffer) - getComposingSpanStart(buffer))
                .coerceIn(0, text.length)
            view.text(SET_COMPOSITION, text.toString(), cursor, cursor)
            return true
        }

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            if (connection !== this) return false
            val marked = composing
            composing = false
            super.commitText(text, newCursorPosition)
            val value = text.toString()
            when {
                marked && value.isEmpty() -> view.text(SET_COMPOSITION, "")
                marked -> view.text(COMMIT_TEXT, value)
                value == "\n" || value == "\r" -> view.key("Enter")
                value.isNotEmpty() -> view.text(COMMIT_TEXT, value)
            }
            return true
        }

        override fun finishComposingText(): Boolean {
            if (connection !== this) return false
            if (composing) {
                composing = false
                view.text(FINISH_COMPOSITION, "")
            }
            return super.finishComposingText()
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            if (connection !== this) return false
            val start = Selection.getSelectionStart(buffer).coerceAtLeast(0)
            val end = Selection.getSelectionEnd(buffer).coerceAtLeast(0)
            // Android counts code units. A browser key deletes a character,
            // including both halves of a supplementary code point.
            val before = beforeLength.coerceIn(0, start)
            val after = afterLength.coerceIn(0, buffer.length - end)
            val back = Character.codePointCount(buffer, start - before, start)
            val forward = Character.codePointCount(buffer, end, end + after)
            super.deleteSurroundingText(before, after)
            return deleteKeys(back, forward)
        }

        override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
            if (connection !== this) return false
            val before = beforeLength.coerceIn(0, Selection.getSelectionStart(buffer).coerceAtLeast(0))
            val after = afterLength.coerceIn(0, buffer.length - Selection.getSelectionEnd(buffer).coerceAtLeast(0))
            super.deleteSurroundingTextInCodePoints(before, after)
            return deleteKeys(before, after)
        }

        private fun deleteKeys(before: Int, after: Int): Boolean {
            repeat(before) { view.key("Backspace") }
            repeat(after) { view.key("Delete") }
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean =
            connection === this && view.dispatchKeyEvent(event)

        override fun performEditorAction(actionCode: Int): Boolean {
            if (connection !== this) return false
            if (composing) finishComposingText()
            view.key("Enter")
            return true
        }

        override fun performContextMenuAction(id: Int): Boolean {
            if (connection !== this) return false
            val key = when (id) {
                android.R.id.selectAll -> "a"
                android.R.id.cut -> "x"
                android.R.id.copy -> "c"
                android.R.id.paste -> "v"
                else -> return false
            }
            view.key(key, 2)
            return true
        }
    }
}
