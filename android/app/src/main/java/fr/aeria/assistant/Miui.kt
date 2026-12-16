package fr.aeria.assistant

import android.app.AppOpsManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings

/**
 * Réglages qui empêchent le téléphone de tuer Aeria. Sur MIUI / HyperOS, sans « Démarrage automatique »,
 * Android ne peut pas relancer le service d'assistant après un nettoyage : le panneau n'entend plus rien.
 */
object Miui {
    /** Opération MIUI « démarrage automatique » (non publique). */
    private const val OP_AUTOSTART = 10008

    val isMiui: Boolean = Build.MANUFACTURER.equals("Xiaomi", true) || Build.BRAND.lowercase() in setOf("xiaomi", "redmi", "poco")

    /** true / false sur MIUI quand on sait le lire ; null ailleurs ou si on ne peut pas. */
    fun autostart(c: Context): Boolean? {
        if (!isMiui) return null
        return try {
            val ops = c.getSystemService(AppOpsManager::class.java)
            val m = AppOpsManager::class.java.getMethod("checkOpNoThrow", Int::class.javaPrimitiveType, Int::class.javaPrimitiveType, String::class.java)
            m.invoke(ops, OP_AUTOSTART, c.applicationInfo.uid, c.packageName) as Int == AppOpsManager.MODE_ALLOWED
        } catch (_: Throwable) { null }
    }

    fun openAutostart(c: Context) {
        val tries = listOf(
            Intent().setComponent(ComponentName("com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity")),
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${c.packageName}")),
        )
        for (i in tries) if (runCatching { c.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess) return
    }

    fun batteryFree(c: Context) = c.getSystemService(PowerManager::class.java)?.isIgnoringBatteryOptimizations(c.packageName) == true

    @android.annotation.SuppressLint("BatteryLife")
    fun askBattery(c: Context) {
        val ok = runCatching {
            c.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${c.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }.isSuccess
        if (!ok) runCatching { c.startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }
}
