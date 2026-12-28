package fr.aeria.assistant

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.Network
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import java.net.HttpURLConnection
import kotlin.concurrent.thread

/**
 * Requête longue en cours, tenue par `LinkService` : de quoi la couper depuis un autre fil, et garder le téléphone
 * éveillé le temps de traiter la réponse (en veille, il se rendormirait au milieu).
 */
class Line(private val wake: PowerManager.WakeLock) {
    @Volatile private var con: HttpURLConnection? = null
    /** Dernière réponse du serveur (temps écoulé, veille comprise). */
    @Volatile var heard = SystemClock.elapsedRealtime()
        private set
    /** Le dernier échange a raté. */
    @Volatile var failed = false

    fun opened(c: HttpURLConnection) { con = c }

    fun replied() {
        wake.acquire(30_000)
        heard = SystemClock.elapsedRealtime()
    }

    /** Coupe la requête (jamais sur le fil principal : fermer une connexion HTTPS écrit sur le réseau). */
    fun cut() { thread { runCatching { con?.disconnect() } } }
}

/**
 * Réception instantanée, appli fermée : un service au premier plan garde une requête longue ouverte vers le relais.
 * Ce que le PC envoie (fichiers, liens, rappels…) arrive aussitôt, sans passer par les serveurs de Google. Android
 * impose une notification permanente. `SyncJob` (15 min) reste en secours et relance une connexion morte.
 */
class LinkService : Service() {
    private lateinit var wake: PowerManager.WakeLock
    private lateinit var line: Line
    private val lock = Object()
    @Volatile private var stop = false
    /** `kick` demandé : ne pas attendre avant de réessayer. */
    private var hurry = false
    private var worker: Thread? = null
    private var network: Network? = null

    private val networks = object : ConnectivityManager.NetworkCallback() {
        // Changement de réseau : l'ancienne connexion est morte, mais rien ne le dit.
        override fun onAvailable(n: Network) {
            val old = network
            network = n
            if (old != null && old != n) line.cut()
            hurry()
        }

        override fun onLost(n: Network) {
            if (network == n) line.cut()
        }
    }

    /** Ces annonces n'arrivent qu'à une appli déjà lancée : d'où leur place ici. */
    private val battery = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) = PhoneBattery.check(c, i)
    }

    override fun onBind(i: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        wake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "aeria:reception")
        wake.setReferenceCounted(false)
        line = Line(wake)
        runCatching { getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(networks) }
        registerReceiver(battery, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    }

    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        try {
            startForeground(NOTE, notification())
        } catch (e: Exception) {
            // Relancé par Android à un moment où il l'interdit : `SyncJob` réessaiera.
            Log.w(TAG, "réception instantanée refusée", e)
            stopSelf()
            return START_NOT_STICKY
        }
        if (!wanted(this)) { stopSelf(); return START_NOT_STICKY }
        running = this
        PhoneNotes.wake(this)
        if (worker == null) worker = thread(name = "aeria-reception") { listen() }
        return START_STICKY
    }

    override fun onDestroy() {
        stop = true
        if (running === this) running = null
        runCatching { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(networks) }
        runCatching { unregisterReceiver(battery) }
        line.cut()
        hurry()
        if (wake.isHeld) wake.release()
        super.onDestroy()
    }

    private fun listen() {
        var pause = FIRST_PAUSE
        while (!stop && wanted(this)) {
            AeriaSync.listen(this, WAIT_S, line)
            if (stop) break
            if (line.failed) {
                synchronized(lock) {
                    if (!hurry) lock.wait(pause)
                    hurry = false
                }
                pause = minOf(pause * 2, LAST_PAUSE)
            } else {
                pause = FIRST_PAUSE
                // Le temps que la requête suivante parte, puis le téléphone peut se rendormir.
                wake.acquire(3_000)
            }
        }
        if (!stop) stopSelf()
    }

    private fun hurry() = synchronized(lock) { hurry = true; lock.notifyAll() }

    private fun notification(): Notification {
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Réception instantanée", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Notification permanente imposée par Android. Tu peux la masquer, la réception continue."
                setShowBadge(false)
            })
        val open = PendingIntent.getActivity(this, 2, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notif)
            .setColor(AeriaStyle.accent(this))
            .setContentTitle("Prêt à recevoir du PC")
            .setContentIntent(open)
            .setOngoing(true)
            .setShowWhen(false)
            .build()
    }

    companion object {
        private const val TAG = "Aeria"
        private const val CHANNEL = "reception"
        private const val NOTE = 7301
        /** Attente demandée au relais (`MAX_WAIT`) : longue pour la batterie, plus courte que l'oubli des opérateurs. */
        private const val WAIT_S = 240
        private const val FIRST_PAUSE = 2_000L
        private const val LAST_PAUSE = 300_000L

        @Volatile private var running: LinkService? = null

        private fun prefs(c: Context) = c.getSharedPreferences("sync-options", Context.MODE_PRIVATE)
        fun enabled(c: Context) = prefs(c).getBoolean("instant", true)
        fun setEnabled(c: Context, on: Boolean) { prefs(c).edit().putBoolean("instant", on).apply(); plan(c) }

        /** Réglage activé et téléphone relié à un compte. */
        fun wanted(c: Context) = enabled(c) && AeriaSync.account(c) != null

        /** Démarre ou arrête le service selon le réglage et le compte ; relance une connexion restée muette. */
        fun plan(c: Context) {
            val i = Intent(c, LinkService::class.java)
            if (!wanted(c)) { c.stopService(i); return }
            val s = running
            if (s != null) {
                if (SystemClock.elapsedRealtime() - s.line.heard > (WAIT_S + 60) * 1000L) kick()
                return
            }
            // Android 12+ : interdit depuis l'arrière-plan, sauf démarrage du téléphone ou batterie sans restriction.
            try { c.startForegroundService(i) } catch (e: Exception) { Log.i(TAG, "réception instantanée pas démarrée : ${e.message}") }
        }

        /** Coupe la requête en cours et en refait une tout de suite (autre compte, connexion morte). */
        fun kick() { running?.let { it.line.cut(); it.hurry() } }
    }
}
