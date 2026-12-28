package fr.aeria.assistant

import android.app.Activity
import android.os.Bundle
import android.util.Base64
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * Essai des notifications vers un relais local (`adb reverse tcp:18480 tcp:18480`), sans toucher au compte de l'appli :
 * `am start -n fr.aeria.assistant.dev/fr.aeria.assistant.NotesTrial --es space … --es token … --es key <Base64>`.
 * Sans ces trois valeurs : le compte de l'appli, et seulement les faux messages. Dure jusqu'à l'arrêt de l'appli.
 */
class NotesTrial : Activity() {
    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        fun get(k: String) = intent.getStringExtra(k).orEmpty()
        // Faux messages d'adb : `cmd notification post`.
        PhoneNotes.CHATS += "com.android.shell"
        if (get("space").isEmpty()) return finish()
        val a = AeriaSync.Account("http://127.0.0.1:18480", get("space"), get("token"), Base64.decode(get("key"), Base64.DEFAULT), "")
        PhoneNotes.trial = a
        thread {
            while (PhoneNotes.trial === a) runCatching {
                val (code, body) = AeriaSync.raw(a, "GET", "/v1/changes?since=0&wait=25&live=${PhoneNotes.cursor}", null)
                if (code == 200) PhoneNotes.receive(a, JSONObject(String(body)).optJSONObject("live"))
            }.onFailure { Thread.sleep(1000) }
        }
        finish()
    }
}
