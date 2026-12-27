package fr.aeria.assistant

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * Batterie faible, dite au PC par la liste synchronisée `phoneLow` : un élément par téléphone, présent seulement
 * tant qu'il est faible et débranché. Rien ne part entre deux paliers : le journal du relais ne grossit pas.
 */
object PhoneBattery {
    const val LIST = "phoneLow"
    private const val DAY = 86_400_000L

    @Volatile private var last = -1

    /** Palier atteint : 20, 10, ou 0 si tout va bien. `was` : palier d'avant, gardé si le niveau hésite. */
    fun step(level: Int, plugged: Boolean, was: Int): Int = when {
        plugged || level < 0 -> 0
        level <= 10 || (was == 10 && level <= 12) -> 10
        level <= 20 || (was == 20 && level <= 22) -> 20
        else -> 0
    }

    /** `i` : dernier état envoyé par Android, sinon on le demande. Le travail se fait à part. */
    fun check(c: Context, i: Intent? = null) {
        val app = c.applicationContext
        val s = i ?: app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return
        val level = s.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) * 100 / maxOf(1, s.getIntExtra(BatteryManager.EXTRA_SCALE, 100))
        val plugged = s.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0
        // Android prévient souvent (température, tension) : on ne lit les fichiers qu'au changement de palier.
        if (AeriaSync.account(app) == null) { last = -1; return }
        if (last >= 0 && step(level, plugged, last) == last) return
        val wake = app.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "aeria:batterie")
        // Le temps que le changement parte, même écran éteint.
        wake.acquire(15_000)
        thread(name = "aeria-batterie") { tell(app, level, plugged) }
    }

    @Synchronized
    private fun tell(c: Context, level: Int, plugged: Boolean) {
        val p = c.getSharedPreferences("battery", Context.MODE_PRIVATE)
        val id = p.getString("id", null) ?: AeriaSync.uid().also { p.edit().putString("id", it).commit() }
        synchronized(AeriaSync) {
            val a = AeriaSync.load(c, LIST)
            val was = PhoneChat.find(a, id)?.optInt("step") ?: 0
            val now = step(level, plugged, was)
            if (now != was) {
                if (was != 0) AeriaSync.remove(c, LIST, id)
                if (now != 0) AeriaSync.add(c, LIST, JSONObject().put("id", id).put("name", Build.MODEL ?: "").put("level", level)
                    .put("step", now).put("created", System.currentTimeMillis()), System.currentTimeMillis() - DAY)
            }
            last = now
        }
    }
}
