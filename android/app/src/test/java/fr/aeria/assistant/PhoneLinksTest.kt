package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneLinksTest {
    @Test
    fun pagesWebSeulement() {
        assertTrue(PhoneLinks.valid("https://exemple.fr/a?b=c"))
        for (no in listOf("intent://x#Intent;end", "file:///sdcard/a", "tel:112", "https://a b", "")) assertFalse(no, PhoneLinks.valid(no))
    }

    @Test
    fun numerosEtAdresses() {
        fun label(url: String) = PhoneLinks.label(PhoneLinks.kind(url)!!, url)
        assertEquals(PhoneLinks.Kind.CALL, PhoneLinks.kind("tel:+33639981234"))
        assertEquals("Appeler le +33639981234", label("tel:+33639981234").first)
        assertEquals("Écrire au 06 39 98 12 34", label("smsto:0639981234").first)
        assertEquals("12 rue de l'Été, Lyon", label("geo:0,0?q=12%20rue%20de%20l%27%C3%89t%C3%A9%2C%20Lyon").second)
        for (no in listOf("tel:*21*0639981234%23", "tel:#31#0639981234", "tel:0639981234;ext=1", "smsto:0639981234?body=a", "geo:1,2", "tel:", "intent://x"))
            assertNull(no, PhoneLinks.kind(no))
    }

    @Test
    fun nomDuSite() {
        assertEquals("exemple.fr", PhoneLinks.site("https://www.exemple.fr:8080/a"))
        assertEquals("vrai.fr", PhoneLinks.site("https://banque.fr@vrai.fr/"))
    }
}
