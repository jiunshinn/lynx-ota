package com.lynx.kotlinemptyproject

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.widget.FrameLayout
import android.widget.TextView
import com.lynx.tasm.LynxView
import com.lynx.tasm.LynxViewBuilder
import com.lynx.xelement.XElementBehaviors
import dev.lynxota.LynxOtaRuntime
import dev.lynxota.LynxOtaTemplateProvider
import dev.lynxota.LynxOtaViewClient
import uniffi.lynx_ota_ffi.OtaCheckResult

class MainActivity : Activity() {
    private lateinit var status: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val lynxView: LynxView = buildLynxView()
        val uri = "main.lynx.bundle"

        LynxOtaRuntime.ota?.let { ota ->
            lynxView.addLynxViewClient(LynxOtaViewClient(ota) {
                Log.i(TAG, "rollback, reloading")
                lynxView.renderTemplateUrl(uri, "")
                refreshStatus("rolled back")
            })
        }

        status = TextView(this).apply {
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.argb(150, 0, 0, 0))
            typeface = Typeface.MONOSPACE
            textSize = 12f
            setPadding(32, 24, 32, 24)
        }
        val root = FrameLayout(this)
        root.addView(lynxView, FrameLayout.LayoutParams(-1, -1))
        root.addView(status, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM).apply { bottomMargin = 160 })
        setContentView(root)
        refreshStatus("checking...")

        lynxView.renderTemplateUrl(uri, "")

        LynxOtaRuntime.checkForUpdateInBackground { result ->
            val text = result.fold({ "check: ${describe(it)}" }, { "check failed: ${it.message}" })
            Log.i(TAG, text)
            runOnUiThread { refreshStatus(text) }
        }
    }

    // Data classes print their fields; objects would print as Class@hash.
    private fun describe(r: OtaCheckResult): String = when (r) {
        is OtaCheckResult.UpToDate -> "upToDate"
        is OtaCheckResult.RevertScheduled -> "revertScheduled"
        else -> r.toString()
    }

    private fun refreshStatus(extra: String) {
        val b = LynxOtaRuntime.ota?.activeBundle()
        val bundle = b?.let { it.releaseId + if (it.isTrial) " (trial)" else "" } ?: "embedded"
        status.text = "bundle: $bundle\n$extra"
    }

    private fun buildLynxView(): LynxView {
        val viewBuilder = LynxViewBuilder()
        viewBuilder.addBehaviors(XElementBehaviors().create())
        viewBuilder.setTemplateProvider(LynxOtaTemplateProvider(this, LynxOtaRuntime.ota))
        return viewBuilder.build(this)
    }

    companion object {
        private const val TAG = "lynx-ota-test"
    }
}
