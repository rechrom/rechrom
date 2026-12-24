package org.rechrom.android

import android.app.Activity
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.window.OnBackInvokedDispatcher
import org.rechrom.platform.BrowserView

class MainActivity : Activity() {
    private lateinit var browser: BrowserView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.setDecorFitsSystemWindows(false)
        browser = BrowserView(this)
        setContentView(browser)
        openLink(intent)
        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT, browser::back
            )
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openLink(intent)
    }

    private fun openLink(intent: Intent) {
        if (intent.action != Intent.ACTION_VIEW) return
        val url = intent.data ?: return
        // Explicit intents can bypass the manifest's scheme filter.
        if ((url.scheme == "http" || url.scheme == "https") && !url.host.isNullOrEmpty()) {
            browser.open(url.toString())
        }
    }

    @Deprecated("For API 30–32")
    override fun onBackPressed() = browser.back()

    override fun onResume() {
        super.onResume()
        browser.resume()
    }

    override fun onPause() {
        browser.pause()
        super.onPause()
    }

    override fun onDestroy() {
        browser.destroy()
        super.onDestroy()
    }
}
