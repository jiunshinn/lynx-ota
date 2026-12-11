package dev.lynxota

import android.content.Context
import com.lynx.tasm.provider.AbsTemplateProvider
import java.io.File
import uniffi.lynx_ota_ffi.LynxOta

/**
 * `AbsTemplateProvider` that serves files from the active OTA release and
 * falls back to the app's assets.
 *
 *     viewBuilder.setTemplateProvider(LynxOtaTemplateProvider(this, LynxOtaRuntime.ota))
 *
 * Lazy bundles and other files requested through the provider resolve
 * inside the same release, so a new main bundle never loads old sub-bundles.
 */
class LynxOtaTemplateProvider(
    context: Context,
    private val ota: LynxOta?,
) : AbsTemplateProvider() {
    private val appContext = context.applicationContext

    override fun loadTemplate(uri: String, callback: Callback) {
        Thread {
            try {
                val otaFile = ota?.resolve(uri)?.let(::File)
                val bytes = otaFile?.readBytes() ?: appContext.assets.open(uri).use { it.readBytes() }
                callback.onSuccess(bytes)
            } catch (e: Exception) {
                callback.onFailed(e.message ?: "failed to load $uri")
            }
        }.start()
    }
}
