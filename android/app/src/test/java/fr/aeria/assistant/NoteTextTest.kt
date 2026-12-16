package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NoteTextTest {
    @Test
    fun allerRetour() {
        // HTML tel que l'écrit `to_html` du dock.
        val html = "<h1>Courses</h1><p>Pour&nbsp;samedi &amp; dimanche</p><ul data-check=\"\"><li>lait</li>" +
            "<li class=\"done\">pain</li></ul><ol><li>un</li><li>deux</li></ol><ul><li>puce</li></ul>" +
            "<blockquote>citation</blockquote><p><br></p><p>fin</p>"
        val text = NoteText.toText(html)
        assertEquals("# Courses\nPour samedi & dimanche\n☐ lait\n☑ pain\n1. un\n2. deux\n• puce\n> citation\n\nfin", text)
        assertEquals(html.replace("Pour&nbsp;samedi", "Pour samedi"), NoteText.toHtml(text))
    }

    @Test
    fun miseEnForme() {
        assertTrue(NoteText.rich("<p>un <b>mot</b></p>"))
        assertFalse(NoteText.rich("<blockquote>x</blockquote><p>ok</p>"))
        assertEquals("<p>a &nbsp;b&nbsp;</p>", NoteText.toHtml("a  b "))
        assertEquals("un mot", NoteText.preview("<p>un <b>mot</b></p>"))
    }

    @Test
    fun styleGarde() {
        // HTML du dock avec styles imbriqués : l'aller-retour le rend tel quel.
        val html = "<h1>Titre <b>gras</b></h1><p>Du <b>gras</b>, <i>penché</i>, <u>souligné</u>, <s>barré</s> et <mark><b>surligné</b></mark></p>" +
            "<ul data-check=\"\"><li class=\"done\"><i>fait</i></li></ul>"
        val d = NoteText.toStyled(html)
        assertEquals("# Titre gras\nDu gras, penché, souligné, barré et surligné\n☑ fait", d.text)
        assertEquals(NoteText.BOLD, d.style[d.text.indexOf("gras")])
        assertEquals(NoteText.MARK or NoteText.BOLD, d.style[d.text.indexOf("surlign")])
        assertEquals(html, NoteText.toHtml(d))
    }

    @Test
    fun styleSurLigneVide() {
        val d = NoteText.toStyled("<p><b>a</b></p><p><br></p><p>b</p>")
        assertEquals("a\n\nb", d.text)
        assertEquals("<p><b>a</b></p><p><br></p><p>b</p>", NoteText.toHtml(d))
    }
}
