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

class LocalNearbyTest {
    private val A = LocalAssistant.Actions
    private fun n(s: String) = A.nearby(s)?.let { it.kind + ":" + it.args[0] }

    @Test
    fun lieuxProches() {
        assertEquals("carte:Intermarché", n("trouve l'Intermarché le plus proche"))
        assertEquals("carte:Intermarché", n("Trouve-moi l’Intermarché le plus proche ?"))
        assertEquals("carte:pharmacie", n("une pharmacie près de moi"))
        assertEquals("carte:boulangerie", n("où est la boulangerie la plus proche"))
        assertEquals("carte:McDo", n("il y a un McDo dans le coin ?"))
        assertEquals("carte:station essence", n("cherche une station essence autour de moi"))
        assertEquals("itineraire:Carrefour", n("emmène-moi au Carrefour le plus proche"))
        assertEquals("carte:passer le code", n("où est-ce que je peux passer mon code près de chez moi"))
        assertEquals("carte:passer le code", n("où est-ce que je peux passer mon code proche de chez moi"))
        assertEquals("carte:boulangerie", n("une boulangerie pas loin de chez moi"))
        assertEquals("carte:kebab", n("un kebab dans mon quartier"))
        assertEquals("carte:cinéma", n("un cinéma aux alentours"))
        assertEquals("carte:acheter du pain", n("Où puis-je acheter du pain autour de moi ?"))
        assertEquals("carte:manger", n("où est-ce qu'on peut manger dans le coin"))
        assertEquals("carte:distributeur", n("est-ce qu'il y a un distributeur près d'ici"))
        assertEquals("carte:garer la voiture", n("où je peux garer ma voiture à proximité"))
    }

    @Test
    fun pasUnLieu() {
        assertEquals(null, n("rappelle-moi d'appeler Paul demain"))
        assertEquals(null, n("quelle est la planète la plus proche du soleil et pourquoi est-elle si chaude"))
        assertEquals(null, n("le plus proche"))
    }
}

class LocalQuickTest {
    private val A = LocalAssistant.Actions
    private fun q(s: String) = A.calcQuestion(s)?.args?.get(0)

    @Test
    fun descriptionsRecopiees() {
        val s = "Le calcul donne 1060.\n\n[[rappel|2026-12-16T09:00|none|x]] : créer un rappel pour confirmer ce résultat\n\n[[note|1060]] : noter le résultat du calcul"
        assertEquals("Le calcul donne 1060.", A.clean(s))
    }

    @Test
    fun calculRecopieSansNombre() {
        val acts = A.parse("[[calcul|(12,5*3)+20 % de 80]]")
        assertEquals(0, A.keep("où est-ce que je peux passer mon code", acts, emptyList(), emptyList()).size)
        assertEquals(1, A.keep("combien coûtent 3 pizzas à 12 euros", acts, emptyList(), emptyList()).size)
        assertEquals(1, A.keep("la moitié de douze", acts, emptyList(), emptyList()).size)
    }

    @Test
    fun calculs() {
        assertEquals("16 x 10 + 30 x 30", q("combien font 16 x 10 + 30 x 30"))
        assertEquals("12,5*3", q("Combien fait 12,5*3 ?"))
        assertEquals("20 % de 80", q("20 % de 80"))
        assertEquals("(4+5)/3", q("calcule (4+5)/3"))
        assertEquals("1060", LocalTools.show(LocalTools.calc(q("combien font 16 x 10 + 30 x 30")!!)!!).replace("\u202f", "").replace(" ", ""))
    }

    @Test
    fun pasUnCalcul() {
        assertEquals(null, q("rappelle-moi dans 10 min"))
        assertEquals(null, q("combien de temps pour aller à Lyon"))
        assertEquals(null, q("2026"))
        assertEquals(null, q("combien font les impôts en 2026"))
    }
}

class LocalMessageTest {
    private val A = LocalAssistant.Actions
    private fun m(s: String) = A.message(s)?.let { it.kind + ":" + it.args.joinToString("|") }

    @Test
    fun sms() {
        assertEquals("sms:Sandrine|coucou", m("envoie coucou à Sandrine"))
        assertEquals("sms:Sandrine|coucou", m("Envoie « coucou » à Sandrine stp"))
        assertEquals("sms:Paul|j'arrive dans 10 minutes", m("dis à Paul que j'arrive dans 10 minutes"))
        assertEquals("sms:Maman|je rentre tard", m("envoie un message à Maman : je rentre tard"))
        assertEquals("sms:Léo|on se voit demain", m("écris à Léo pour lui dire qu'on se voit demain"))
        assertEquals("sms:Paul|", m("envoie un SMS à Paul"))
    }

    @Test
    fun appels() {
        assertEquals("appeler:Paul", m("appelle Paul"))
        assertEquals("appeler:Jean Dupont", m("Aeria, appelle Jean Dupont s'il te plaît"))
        assertEquals("appeler:Maman", m("téléphone à Maman"))
    }

    @Test
    fun pasUnMessage() {
        assertEquals(null, m("envoie le fichier à Paul"))
        assertEquals(null, m("comment envoyer un colis"))
        assertEquals(null, m("rappelle-moi d'appeler Paul"))
        assertEquals(null, m("appelle-moi demain si tu peux car je ne serai pas là avant"))
    }
}


class LocalConfirmTest {
    private val A = LocalAssistant.Actions

    @Test
    fun confirmationReprendLaProposition() {
        val before = listOf("user" to "Spotify", "assistant" to "Je peux ouvrir Spotify pour toi.")
        val asked = A.asked("vas-y", before)
        assertEquals(1, A.keep(asked, A.parse("[[ouvrir|Spotify]]"), emptyList(), emptyList()).size)
        assertEquals("quelle heure est-il", A.asked("quelle heure est-il", before))
    }
}
