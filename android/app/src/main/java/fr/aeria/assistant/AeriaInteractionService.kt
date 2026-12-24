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
        LinkService.plan(this)
    }

    override fun onShutdown() {
        if (running === this) running = null
        super.onShutdown()
    }

    companion object {
        /** Instance active (même processus), pour le bouton de test de l'appli. */
        @Volatile var running: AeriaInteractionService? = null
            private set

        /**
         * Aeria est l'assistant, mais Android ne lui a pas relié son service (après un arrêt forcé ou une
         * autorisation changée, MIUI ne le relance pas). Le panneau s'ouvre encore, mais le micro lui est
         * coupé en silence. Seul l'utilisateur peut réparer : choisir un autre assistant puis Aeria.
         */
        fun detached(c: android.content.Context): Boolean {
            if (running != null) return false
            return c.getSystemService(android.app.role.RoleManager::class.java)?.isRoleHeld(android.app.role.RoleManager.ROLE_ASSISTANT) == true
        }

        /** Ouvre le panneau comme le ferait le raccourci assistant. */
        fun showPanel(): Boolean {
            val s = running ?: return false
            s.showSession(Bundle(), VoiceInteractionSession.SHOW_WITH_ASSIST or VoiceInteractionSession.SHOW_WITH_SCREENSHOT)
            return true
        }
    }
}
