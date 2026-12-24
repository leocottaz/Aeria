package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneLinksTest {
    @Test
    fun pagesWebSeulement() {
        assertTrue(PhoneLinks.valid("https://exemple.fr/a?b=c"))
        for (no in listOf("intent://x#Intent;end", "file:///sdcard/a", "tel:112", "https://a b", "")) assertFalse(no, PhoneLinks.valid(no))
    }

    @Test
    fun nomDuSite() {
        assertEquals("exemple.fr", PhoneLinks.site("https://www.exemple.fr:8080/a"))
        assertEquals("vrai.fr", PhoneLinks.site("https://banque.fr@vrai.fr/"))
    }
}
