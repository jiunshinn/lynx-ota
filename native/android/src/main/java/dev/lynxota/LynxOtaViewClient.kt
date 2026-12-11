package dev.lynxota

import android.os.Handler
import android.os.Looper
import android.util.Log
import com.lynx.tasm.LynxError
import com.lynx.tasm.LynxViewClient
import uniffi.lynx_ota_ffi.LynxOta
import uniffi.lynx_ota_ffi.OtaFailureAction

/**
 * Confirms a release on first screen and rolls back a trial release that
 * fails before it.
 *
 *     lynxView.addLynxViewClient(LynxOtaViewClient(ota) {
 *         lynxView.renderTemplateUrl("main.lynx.bundle", "")
 *     })
 *
 * @param reload runs on the main thread after a rollback. Load the same URL
 *   again; the provider now serves the fallback.
 * @param shouldRollback which errors before first screen discard a trial
 *   release. Default: fatal errors and JS errors.
 */
class LynxOtaViewClient(
    private val ota: LynxOta,
    private val shouldRollback: (LynxError) -> Boolean = { it.isFatal || it.isJSError },
    private val reload: () -> Unit,
) : LynxViewClient() {
    private val main = Handler(Looper.getMainLooper())

    override fun onFirstScreen() {
        runCatching { ota.confirmLaunch() }.onFailure { Log.w("lynx-ota", "confirm failed: ${it.message}") }
    }

    override fun onReceivedError(error: LynxError?) {
        if (error == null || !shouldRollback(error)) return
        val action = runCatching { ota.reportLaunchFailure(error.msg ?: error.toString()) }.getOrNull()
        if (action is OtaFailureAction.Reload) main.post(reload)
    }
}
