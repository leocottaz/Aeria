package fr.aeria.assistant

import android.os.Bundle
import android.service.voice.VoiceInteractionService
import android.service.voice.VoiceInteractionSession
import android.util.Log

/** Service actif tant qu'Aeria est l'assistant par défaut. Le système
 *  demande une session à [AeriaSessionService] à chaque raccourci. */
class AeriaInteractionService : VoiceInteractionService() {

    override fun onReady() {
        super.onReady()
        running = this
        Log.i("Aeria", "service d'assistant prêt")
    }

    override fun onShutdown() {
        if (running === this) running = null
        super.onShutdown()
    }

    companion object {
        /** Instance active (même processus), pour le bouton de test de l'appli. */
        @Volatile var running: AeriaInteractionService? = null
            private set

        private var revived = 0L

        /**
         * Après une autorisation changée, Android tue l'appli et MIUI ne relie plus le service d'assistant :
         * le panneau s'ouvre encore, mais le micro lui est refusé. Changer un composant de l'appli
         * (PACKAGE_CHANGED) pousse le système à relier le service de nouveau.
         */
        fun revive(c: android.content.Context) {
            if (running != null) return
            val held = c.getSystemService(android.app.role.RoleManager::class.java)?.isRoleHeld(android.app.role.RoleManager.ROLE_ASSISTANT) == true
            val now = System.currentTimeMillis()
            if (!held || now - revived < 30_000) return
            revived = now
            Log.w("Aeria", "service d'assistant non relié : on le relance")
            val pm = c.packageManager
            val cn = android.content.ComponentName(c, "fr.aeria.assistant.Revive")
            val kill = android.content.pm.PackageManager.DONT_KILL_APP
            runCatching {
                pm.setComponentEnabledSetting(cn, android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_ENABLED, kill)
                pm.setComponentEnabledSetting(cn, android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED, kill)
            }.onFailure { Log.w("Aeria", "relance du service", it) }
        }

        /** Ouvre le panneau comme le ferait le raccourci assistant. */
        fun showPanel(): Boolean {
            val s = running ?: return false
            s.showSession(Bundle(), VoiceInteractionSession.SHOW_WITH_ASSIST or VoiceInteractionSession.SHOW_WITH_SCREENSHOT)
            return true
        }
    }
}
