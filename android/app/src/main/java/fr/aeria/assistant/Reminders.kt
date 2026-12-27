package fr.aeria.assistant

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import org.json.JSONArray
import org.json.JSONObject
import java.util.Calendar

/**
 * Rappels sur le téléphone : mêmes données et mêmes règles que le dock (`Model::check`, `next_occurrence`).
 * Une seule alarme est programmée, pour la prochaine échéance ; quand elle sonne, tout ce qui est dû est notifié.
 */
object Reminders {
    private const val CHANNEL = "rappels"
    const val FIRE = "fr.aeria.assistant.FIRE"
    const val DONE = "fr.aeria.assistant.DONE"
    const val SNOOZE = "fr.aeria.assistant.SNOOZE"

    /** Répétitions, comme le dock : valeur, libellé. */
    val REPEATS = listOf("none" to "Une fois", "daily" to "Chaque jour", "weekdays" to "Jours ouvrés", "weekly" to "Chaque semaine")

    fun all(c: Context): List<JSONObject> = AeriaSync.load(c, "reminders").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }

    /** Ont sonné, pas encore faits : les plus récents d'abord. */
    fun pending(c: Context) = all(c).filter { !it.optBoolean("done") && it.optLong("firedAt") > 0 }.sortedByDescending { it.optLong("firedAt") }
    fun upcoming(c: Context) = all(c).filter { !it.optBoolean("done") && it.optLong("firedAt") == 0L }.sortedBy { it.optLong("due") }
    fun finished(c: Context) = all(c).filter { it.optBoolean("done") }.sortedByDescending { it.optLong("doneAt") }.take(15)

    private fun edit(c: Context, f: (JSONArray) -> Unit) {
        val a = AeriaSync.load(c, "reminders")
        f(a)
        AeriaSync.save(c, "reminders", a)
        schedule(c)
    }

    private fun find(a: JSONArray, id: String): Int? = (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id }

    fun add(c: Context, text: String, due: Long, repeat: String) = edit(c) { a ->
        a.put(JSONObject().put("id", AeriaSync.uid()).put("text", text).put("due", due).put("repeat", repeat)
            .put("created", System.currentTimeMillis()).put("firedAt", JSONObject.NULL).put("done", false))
    }

    fun complete(c: Context, id: String) = edit(c) { a ->
        find(a, id)?.let { a.getJSONObject(it).put("done", true).put("doneAt", System.currentTimeMillis()) }
    }

    fun delete(c: Context, id: String) = edit(c) { a -> find(a, id)?.let { a.remove(it) } }

    /** Remet un rappel supprimé ; nouvel identifiant, la suppression de l'ancien a pu déjà partir. */
    fun restore(c: Context, r: JSONObject) = edit(c) { a -> a.put(JSONObject(r.toString()).put("id", AeriaSync.uid())) }

    fun clearFinished(c: Context) = edit(c) { a ->
        for (i in a.length() - 1 downTo 0) if (a.optJSONObject(i)?.optBoolean("done") == true) a.remove(i)
    }

    fun snooze(c: Context, id: String, minutes: Int) = edit(c) { a ->
        val i = find(a, id) ?: return@edit
        val r = a.getJSONObject(i)
        val due = System.currentTimeMillis() + minutes * 60_000L
        if (r.optString("repeat") !in listOf("", "none")) {
            // Un rappel répété garde sa prochaine échéance : on en crée un ponctuel.
            a.put(JSONObject().put("id", AeriaSync.uid()).put("text", r.optString("text")).put("due", due).put("repeat", "none")
                .put("created", System.currentTimeMillis()).put("firedAt", JSONObject.NULL).put("done", false))
        } else {
            r.put("firedAt", JSONObject.NULL).put("created", System.currentTimeMillis()).put("due", due)
        }
    }

    /** Prochaine échéance d'un rappel répété après `now`, à la même heure locale (`next_occurrence` du dock). */
    fun next(due: Long, repeat: String, now: Long): Long {
        val c = Calendar.getInstance().apply { timeInMillis = due }
        while (true) {
            c.add(Calendar.DAY_OF_MONTH, if (repeat == "weekly") 7 else 1)
            val day = c.get(Calendar.DAY_OF_WEEK)
            val weekend = day == Calendar.SATURDAY || day == Calendar.SUNDAY
            if (c.timeInMillis > now && !(repeat == "weekdays" && weekend)) return c.timeInMillis
        }
    }

    /** Ce qui est dû sonne : notification, et le rappel est marqué (ou avance s'il se répète). */
    fun check(c: Context) {
        val now = System.currentTimeMillis()
        val a = AeriaSync.load(c, "reminders")
        val rang = mutableListOf<JSONObject>()
        for (i in 0 until a.length()) {
            val r = a.optJSONObject(i) ?: continue
            val due = r.optLong("due")
            if (r.optBoolean("done") || r.optLong("firedAt") > 0 || due == 0L || due > now) continue
            if (r.optString("repeat") in listOf("", "none")) r.put("firedAt", now)
            else r.put("created", now).put("due", next(due, r.optString("repeat"), now))
            rang += r
        }
        if (rang.isNotEmpty()) {
            AeriaSync.save(c, "reminders", a, auto = true)
            // Un rappel déjà passé depuis longtemps (téléphone éteint) sonne quand même, une fois.
            for (r in rang) notify(c, r.optString("id"), r.optString("text"))
        }
        schedule(c)
    }

    /** Programme l'alarme de la prochaine échéance. */
    fun schedule(c: Context) {
        val am = c.getSystemService(AlarmManager::class.java) ?: return
        val pi = PendingIntent.getBroadcast(c, 0, Intent(c, ReminderReceiver::class.java).setAction(FIRE),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val next = upcoming(c).map { it.optLong("due") }.filter { it > 0 }.minOrNull()
        if (next == null) { am.cancel(pi); return }
        val at = maxOf(next, System.currentTimeMillis() + 1_000)
        if (exactAllowed(c)) am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
        else am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
    }

    /** Alarmes à l'heure exacte permises (Android 12+ : réglage « Alarmes et rappels »). */
    fun exactAllowed(c: Context): Boolean =
        android.os.Build.VERSION.SDK_INT < 31 || c.getSystemService(AlarmManager::class.java)?.canScheduleExactAlarms() == true

    private fun channel(c: Context) {
        val nm = c.getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(NotificationChannel(CHANNEL, "Rappels", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Rappels d'Aeria, synchronisés avec le PC"
            })
        }
    }

    private fun action(c: Context, what: String, id: String, label: String): Notification.Action {
        val pi = PendingIntent.getBroadcast(c, (what + id).hashCode(),
            Intent(c, ReminderReceiver::class.java).setAction(what).putExtra("id", id),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        return Notification.Action.Builder(null, label, pi).build()
    }

    fun notify(c: Context, id: String, text: String) {
        channel(c)
        val open = PendingIntent.getActivity(c, 1, Intent(c, MainActivity::class.java).putExtra("tab", "rappels"),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(c, CHANNEL)
            .setSmallIcon(R.drawable.ic_aeria)
            .setContentTitle(text)
            .setContentText("Rappel d'Aeria")
            .setCategory(Notification.CATEGORY_REMINDER)
            .setColor(AeriaStyle.accent(c))
            .setContentIntent(open)
            .setAutoCancel(true)
            .addAction(action(c, DONE, id, "Fait"))
            .addAction(action(c, SNOOZE, id, "Dans 10 min"))
            .build()
        try {
            c.getSystemService(NotificationManager::class.java).notify(id.hashCode(), n)
        } catch (_: SecurityException) {
            // Notifications refusées : le rappel reste visible dans l'appli.
        }
    }

    fun cancelNotification(c: Context, id: String) = c.getSystemService(NotificationManager::class.java).cancel(id.hashCode())
}

/** Alarme d'un rappel, boutons de la notification, redémarrage du téléphone. */
class ReminderReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        val id = i.getStringExtra("id") ?: ""
        when (i.action) {
            Reminders.FIRE -> Reminders.check(c)
            Reminders.DONE -> { Reminders.complete(c, id); Reminders.cancelNotification(c, id) }
            Reminders.SNOOZE -> { Reminders.snooze(c, id, 10); Reminders.cancelNotification(c, id) }
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED,
            AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED -> {
                Reminders.check(c)
                SyncJob.plan(c)
            }
        }
    }
}

/** Synchro de fond, toutes les 15 minutes environ quand le réseau est là (l'appli fermée). */
class SyncJob : JobService() {
    override fun onStartJob(p: JobParameters): Boolean {
        Thread {
            // Réception instantanée arrêtée par le téléphone, ou connexion morte : on la relance.
            LinkService.plan(this)
            PhoneBattery.check(this)
            AeriaSync.syncBlocking(this)
            Reminders.check(this)
            jobFinished(p, false)
        }.start()
        return true
    }

    override fun onStopJob(p: JobParameters) = true

    companion object {
        fun plan(c: Context) {
            LinkService.plan(c)
            val js = c.getSystemService(JobScheduler::class.java) ?: return
            if (AeriaSync.account(c) == null) { js.cancel(1); return }
            if (js.getPendingJob(1) != null) return
            // Une synchro de fond qui ne peut pas être planifiée ne doit pas fermer l'appli.
            try {
                js.schedule(JobInfo.Builder(1, ComponentName(c, SyncJob::class.java))
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                    .setPeriodic(15 * 60_000L)
                    .setPersisted(true)
                    .build())
            } catch (e: Exception) {
                android.util.Log.w("Aeria", "synchro de fond impossible à planifier", e)
            }
        }
    }
}
