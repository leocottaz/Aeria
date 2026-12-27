package fr.aeria.assistant

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.util.Log

/**
 * Retire ce téléphone du compte sur le serveur, après « Se déconnecter » (`relay::leave` côté dock). L'accès local est
 * déjà effacé : seuls l'adresse et le jeton attendent ici, le temps que le réseau revienne.
 */
class LeaveJob : JobService() {
    override fun onStartJob(p: JobParameters): Boolean {
        Thread {
            var left = false
            for (w in waiting(this)) {
                val (host, token) = w.split(' ', limit = 2)
                if (AeriaSync.leave(host, token)) edit(this) { it - w } else left = true
            }
            jobFinished(p, left)
        }.start()
        return true
    }

    override fun onStopJob(p: JobParameters) = true

    companion object {
        private const val ID = 3
        private const val KEY = "waiting"

        private fun prefs(c: Context) = c.getSharedPreferences("leaving", Context.MODE_PRIVATE)
        private fun waiting(c: Context): Set<String> = prefs(c).getStringSet(KEY, null)?.toSet() ?: emptySet()

        @Synchronized
        private fun edit(c: Context, f: (Set<String>) -> Set<String>) {
            prefs(c).edit().putStringSet(KEY, f(waiting(c))).commit()
        }

        fun start(c: Context, a: AeriaSync.Account) {
            edit(c) { it + "${a.host} ${a.token}" }
            val js = c.getSystemService(JobScheduler::class.java) ?: return
            try {
                js.schedule(JobInfo.Builder(ID, ComponentName(c, LeaveJob::class.java))
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                    .setBackoffCriteria(30_000, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
                    .setPersisted(true)
                    .build())
            } catch (e: Exception) {
                Log.w("Aeria", "retrait du compte impossible à planifier", e)
            }
        }

        /** Même accès repris entre-temps (QR code scanné de nouveau) : on ne le retire plus. */
        fun cancel(c: Context, a: AeriaSync.Account) = edit(c) { it - "${a.host} ${a.token}" }
    }
}
