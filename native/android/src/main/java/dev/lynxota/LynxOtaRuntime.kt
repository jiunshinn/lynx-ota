package dev.lynxota

import android.content.Context
import android.util.Log
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors
import uniffi.lynx_ota_ffi.LynxOta
import uniffi.lynx_ota_ffi.OtaBundle
import uniffi.lynx_ota_ffi.OtaCheckResult
import uniffi.lynx_ota_ffi.OtaConfig

/**
 * Owns the process-wide OTA client. Call [start] in `Application.onCreate`,
 * before any LynxView loads.
 *
 * Requires the generated `uniffi/lynx_ota_ffi/lynx_ota_ffi.kt`, the
 * `liblynx_ota_ffi.so` files from `scripts/build-android.sh`, and
 * `implementation("net.java.dev.jna:jna:5.14.0@aar")`.
 */
object LynxOtaRuntime {
    private const val TAG = "lynx-ota"
    private val executor = Executors.newSingleThreadExecutor()

    @Volatile
    var ota: LynxOta? = null
        private set

    /** The release chosen for this launch, or null for the embedded bundle. */
    @Volatile
    var launchBundle: OtaBundle? = null
        private set

    /** Returns null if the config is invalid; the app then runs its embedded bundle. */
    @Synchronized
    fun start(
        context: Context,
        serverUrl: String,
        appId: String,
        engineVersion: String,
        nativeFingerprint: String,
        trustedKeys: Map<String, String>,
        channel: String = "production",
    ): LynxOta? {
        ota?.let { return it }
        val app = context.applicationContext
        val dataDir = File(app.filesDir, "lynx-ota").apply { mkdirs() }
        val config = OtaConfig(
            serverUrl = serverUrl,
            appId = appId,
            channel = channel,
            platform = "android",
            engineVersion = engineVersion,
            nativeFingerprint = nativeFingerprint,
            deviceId = deviceId(app),
            dataDir = dataDir.absolutePath,
            trustedKeys = trustedKeys,
        )
        return try {
            LynxOta(config).also {
                ota = it
                launchBundle = it.beginLaunch()
            }
        } catch (e: Exception) {
            Log.w(TAG, "disabled: ${e.message}")
            null
        }
    }

    /** Checks for and downloads an update off the main thread. Applies on next launch. */
    fun checkForUpdateInBackground(onResult: ((Result<OtaCheckResult>) -> Unit)? = null) {
        val client = ota ?: return
        executor.execute {
            val result = runCatching { client.checkForUpdate() }
            result.exceptionOrNull()?.let { Log.w(TAG, "update check failed: ${it.message}") }
            onResult?.invoke(result)
        }
    }

    /** Random per-install ID for rollout bucketing. */
    private fun deviceId(context: Context): String {
        val prefs = context.getSharedPreferences("lynx-ota", Context.MODE_PRIVATE)
        prefs.getString("device-id", null)?.let { return it }
        return UUID.randomUUID().toString().also { prefs.edit().putString("device-id", it).apply() }
    }
}
