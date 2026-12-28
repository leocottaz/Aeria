package fr.aeria.assistant

import android.app.Notification
import fr.aeria.assistant.PhoneNotes.Note
import fr.aeria.assistant.PhoneNotes.Out
import fr.aeria.assistant.PhoneNotes.Want
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneNotesTest {
    private val mask = "Le contenu sensible de la notification a été masqué"
    private val all = Want(codes = true, notes = true, apps = setOf("mail"))
    private fun go(n: Note, w: Want = all, chat: Boolean = false, silent: Boolean = false, used: Boolean = false) =
        PhoneNotes.choose(n, w, chat, silent, used, mask)

    @Test
    fun codes() {
        val sms = Note("sms", "Banque", "Votre code est 482913")
        // Même silencieux ou téléphone en main ; le message, lui, reste sur le téléphone.
        assertEquals(Out("Banque", "", "482913"), go(sms, chat = true, silent = true, used = true))
        assertEquals("message demandé aussi", Out("Banque", sms.text, "482913"), go(sms, all.copy(apps = setOf("sms")), chat = true))
        assertNull("codes coupés", go(sms, all.copy(codes = false), chat = true))
        assertNull("autre appli", go(sms))
        assertNull("message ordinaire", go(sms.copy(text = "On se voit demain ?"), chat = true))
        assertEquals(Out("", "", hidden = true), go(sms.copy(text = mask), chat = true))
    }

    @Test
    fun notifications() {
        val mail = Note("mail", "Léa", "Bonjour")
        assertEquals(Out("Léa", "Bonjour"), go(mail))
        assertNull("appli pas cochée", go(mail.copy(pkg = "jeu")))
        assertNull("coupées", go(mail, all.copy(notes = false)))
        assertNull("silencieuse", go(mail, silent = true))
        assertNull("téléphone en main", go(mail, used = true))
        assertNull("masquée", go(mail.copy(text = mask)))
        assertNull("vide", go(Note("mail", "", " ")))
        assertEquals(400, go(mail.copy(text = "a".repeat(5000)))!!.text.length)
    }

    @Test
    fun rienAMontrer() {
        fun quiet(flags: Int = 0, category: String? = null, media: Boolean = false, v: Int = Notification.VISIBILITY_PRIVATE) =
            PhoneNotes.quiet(flags, category, media, v)
        assertFalse(quiet() || quiet(Notification.FLAG_AUTO_CANCEL, Notification.CATEGORY_MESSAGE))
        assertTrue(quiet(Notification.FLAG_GROUP_SUMMARY) && quiet(Notification.FLAG_ONGOING_EVENT) && quiet(Notification.FLAG_LOCAL_ONLY))
        assertTrue(quiet(media = true) && quiet(category = Notification.CATEGORY_PROGRESS) && quiet(v = Notification.VISIBILITY_SECRET))
    }
}
