package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Test

class LocalActionsTest {
    private val A = LocalAssistant.Actions

    @Test
    fun litLesActions() {
        val s = "C'est noté pour demain 9 h.\n[[rappel|2026-12-16T09:00|none|Appeler Paul]]\n[[tache!|Payer le loyer]]\n[[chercher|wifi maison]]"
        val acts = A.parse(s)
        assertEquals(listOf("rappel", "tache!", "chercher"), acts.map { it.kind })
        assertEquals(listOf("2026-12-16T09:00", "none", "Appeler Paul"), acts[0].args)
        assertEquals("C'est noté pour demain 9 h.", A.clean(s))
    }

    @Test
    fun cacheLActionEntamee() {
        assertEquals("Je m'en occupe.", A.clean("Je m'en occupe.\n[[rappel|2026-12", partial = true))
        assertEquals("a [b] c", A.clean("a [b] c", partial = true))
    }
}

class LocalActionsKeepTest {
    private val A = LocalAssistant.Actions

    @Test
    fun rienSansDemande() {
        val acts = A.parse("Bonjour !\n[[tache|Voir architecture DB AREA]]\n[[tache|Nouvelle chose]]")
        assertEquals(0, A.keep("Test", acts, listOf("Voir architecture DB AREA"), emptyList()).size)
    }

    @Test
    fun pasDeDoublon() {
        val acts = A.parse("Ajouté.\n[[tache|voir architecture db area]]\n[[tache|Acheter du pain]]\n[[tache|Acheter du pain]]")
        val kept = A.keep("Ajoute acheter du pain à ma liste", acts, listOf("Voir architecture DB AREA"), emptyList())
        assertEquals(listOf(listOf("Acheter du pain")), kept.map { it.args })
    }

    @Test
    fun rappelDemande() {
        val acts = A.parse("[[rappel|2026-12-16T09:00|none|Appeler Paul]]")
        assertEquals(1, A.keep("rappelle-moi d'appeler Paul demain à 9h", acts, emptyList(), emptyList()).size)
    }
}

class LocalAppsTest {
    @Test
    fun trouveLAppli() {
        val apps = listOf("Messages", "Messenger", "Google Messages", "Spotify", "Météo")
        assertEquals("Messages", LocalAssistant.Apps.best("messages", apps))
        assertEquals("Spotify", LocalAssistant.Apps.best("spoti", apps))
        assertEquals("Météo", LocalAssistant.Apps.best("meteo", apps))
    }

    @Test
    fun ouvrirDemande() {
        val acts = LocalAssistant.Actions.parse("Je l'ouvre.\n[[ouvrir|Messages]]")
        assertEquals(1, LocalAssistant.Actions.keep("Tu peux lancer l'appli Messages ?", acts, emptyList(), emptyList()).size)
        assertEquals("Mardi.", LocalAssistant.Actions.clean("[Contexte : mardi 15 décembre 2026, 01:13]\nMardi."))
    }
}

class LocalToolsTest {
    private val T = LocalTools

    @Test
    fun calcule() {
        assertEquals(57.5, T.calc("(12,5*3)+20 % de 100")!!, 1e-9)
        assertEquals(1024.0, T.calc("2^10")!!, 1e-9)
        assertEquals(4.0, T.calc("racine carrée de 16")!!, 1e-9)
        assertEquals(-6.0, T.calc("-2 × 3")!!, 1e-9)
        assertEquals(null, T.calc("deux plus deux"))
        assertEquals("1 234,5", T.show(1234.5))
        assertEquals("0,3333333333", T.show(1.0 / 3))
    }

    @Test
    fun convertit() {
        assertEquals("5 miles = 8,04672 km", T.convert("5", "miles", "km"))
        assertEquals("100 °F = 37,77777778 °C", T.convert("100", "°F", "°C"))
        assertEquals("2 tasses = 473,176473 ml", T.convert("2", "tasses", "ml"))
        assertEquals(null, T.convert("3", "kg", "km"))
    }

    @Test
    fun contact() {
        val all = listOf("Paul Martin" to "0601", "Pauline Durand" to "0602", "Léa Petit" to "0603")
        assertEquals("0601", T.bestContact("paul martin", all)?.second)
        assertEquals("0601", T.bestContact("paul", all)?.second)
        assertEquals("0603", T.bestContact("lea", all)?.second)
        assertEquals(null, T.bestContact("marc", all))
    }
}
