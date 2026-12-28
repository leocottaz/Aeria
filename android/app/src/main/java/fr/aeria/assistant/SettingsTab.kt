package fr.aeria.assistant

import android.content.res.ColorStateList
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView

/** Réglages : compte, téléphone, assistant, modèles et mises à jour, en groupes de lignes comme ceux du dock. */
class SettingsTab(private val a: MainActivity) {
    private fun dp(v: Float) = Ui.dp(a, v)
    private val accent get() = AeriaStyle.accent(a)
    private var retry: Runnable? = null

    fun build() {
        val joined = AeriaSync.account(a) != null
        // Les champs de connexion ne sont pas refaits : on peut être en train d'y écrire.
        if (!joined) login()
        val box = LinearLayout(a).apply { orientation = LinearLayout.VERTICAL; layoutParams = Ui.params(a) }
        a.add(box)
        a.fill = fill@{
            if ((AeriaSync.account(a) != null) != joined) { box.post { if (a.tab == MainActivity.Tab.SETTINGS) a.show() }; return@fill }
            box.removeAllViews()
            a.alertRow()?.let { box.addView(it.apply { if (!joined) (layoutParams as LinearLayout.LayoutParams).topMargin = dp(12f) }) }
            if (joined) { account(box); notes(box) }
            phone(box)
            local(box)
            updates(box)
        }
    }

    // ------------------------------------------------------------ briques

    /** Groupe de lignes dans une carte, sous son titre. */
    private fun group(box: LinearLayout, title: String, icon: Int, rows: List<View>) {
        box.addView(Ui.section(a, title, icon, top = if (box.childCount == 0) 4f else 24f).apply { tag = "s:$title" })
        box.addView(Ui.card(a, 10f).apply {
            tag = "g:$title"
            setPadding(dp(16f), dp(4f), dp(16f), dp(4f))
            for ((i, r) in rows.withIndex()) {
                if (i > 0) addView(View(a).apply { setBackgroundColor(a.getColor(R.color.aeria_hover)) }, LinearLayout.LayoutParams(Ui.MATCH, dp(1f)))
                addView(r)
            }
        })
    }

    /** Ligne de réglage : titre, explication, et ce qu'on y fait à droite ou d'un appui. */
    private fun line(title: String, sub: String?, end: View? = null, color: Int? = null, tap: (() -> Unit)? = null) = LinearLayout(a).apply {
        gravity = Gravity.CENTER_VERTICAL
        minimumHeight = dp(56f)
        setPadding(0, dp(11f), 0, dp(11f))
        addView(LinearLayout(a).apply {
            orientation = LinearLayout.VERTICAL
            addView(Ui.text(a, title, 15.5f).apply { if (color != null) setTextColor(color) })
            if (sub != null) addView(Ui.text(a, sub, 13f, 1).apply { setPadding(0, dp(1f), 0, 0) })
        }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
        when {
            end != null -> addView(end, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { marginStart = dp(14f) })
            tap != null && color == null -> addView(Ui.icon(a, R.drawable.l_right, a.getColor(R.color.aeria_fg3)).apply { (layoutParams as LinearLayout.LayoutParams).marginStart = dp(12f) })
        }
        if (tap != null) { Ui.press(this); setOnClickListener { tap() } }
    }

    private fun switch(title: String, sub: String?, on: Boolean, set: (Boolean) -> Unit): View {
        val s = SwitchView(a, on) { set(it); a.update() }
        return line(title, sub, s).apply { setOnClickListener { s.flip() } }
    }

    private fun state(ok: Boolean) = if (ok) Ui.icon(a, R.drawable.l_check, AeriaStyle.GREEN, 20f)
        else Ui.text(a, "Autoriser", 13.5f, bold = true).apply { setTextColor(accent) }

    private fun bar(pct: Int) = ProgressBar(a, null, android.R.attr.progressBarStyleHorizontal).apply {
        max = 100
        progress = pct
        progressTintList = ColorStateList.valueOf(accent)
        layoutParams = Ui.params(a, top = 10f)
    }

    /** Un téléchargement avance : on regarde de nouveau bientôt. */
    private fun again() {
        retry?.let { a.content.removeCallbacks(it) }
        retry = Runnable { if (a.tab == MainActivity.Tab.SETTINGS) a.update() }.also { a.content.postDelayed(it, 900) }
    }

    // ------------------------------------------------------------ compte

    private fun account(box: LinearLayout) {
        val acc = AeriaSync.account(a) ?: return
        val state = when (AeriaSync.online) {
            true -> "À jour"
            false -> "Hors ligne pour l'instant"
            null -> "Connexion…"
        }
        group(box, "Compte", R.drawable.l_user, listOf(
            line(acc.email.ifEmpty { "Jumelé avec le PC" }, "$state · ${acc.host}\nTout passe chiffré : le serveur ne peut pas le lire.",
                Ui.iconButton(a, R.drawable.l_reset, "Synchroniser maintenant") { AeriaSync.syncSoon(a); a.toast("Synchronisation…") }),
            switch("Réception instantanée", if (LinkService.enabled(a)) "Ce que tu envoies du PC arrive tout de suite, même appli fermée. Sa notification permanente peut être masquée (appui long dessus)."
                else "Appli fermée, ce que tu envoies du PC peut mettre 15 minutes ou plus.", LinkService.enabled(a)) { LinkService.setEnabled(a, it) },
            line("Se déconnecter", null, color = AeriaStyle.RED) {
                Sheet.confirm(a, "Se déconnecter ?", "Les données restent sur ce téléphone, mais ne suivront plus tes autres appareils. " +
                    "Il disparaît aussi de la liste des appareils du compte.", "Se déconnecter", danger = true) {
                    AeriaSync.stopLive(); AeriaSync.quit(a); SyncJob.plan(a); a.show()
                }
            },
        ))
    }

    private fun login() {
        val c = Ui.card(a, 0f).apply { setPadding(dp(18f), dp(18f), dp(18f), dp(18f)) }
        c.addView(Ui.heading(a, "Retrouve tout sur ton PC"))
        c.addView(Ui.text(a, (if (AeriaSync.refused(a)) "Le serveur a retiré l'accès de ce téléphone (compte désactivé ou appareil retiré).\n\n" else "") +
            "Connecte-toi avec le compte créé sur le PC (Réglages › Appareils), ou crée-en un. " +
            "Tu peux aussi scanner le QR code « Jumeler un téléphone » du PC.", 14f, 1).apply { layoutParams = Ui.params(a, top = 6f) })
        val email = Ui.field(a, "Adresse e-mail", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS).apply { layoutParams = Ui.params(a, top = 14f) }
        val pass = Ui.field(a, "Mot de passe", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD).apply { layoutParams = Ui.params(a, top = 8f) }
        val err = Ui.text(a, "", 13f).apply { setTextColor(AeriaStyle.RED); visibility = View.GONE; layoutParams = Ui.params(a, top = 8f) }
        c.addView(email); c.addView(pass); c.addView(err)
        lateinit var login: TextView
        lateinit var signup: TextView
        fun go(new: Boolean) {
            val e = email.text.toString().trim()
            val p = pass.text.toString()
            val problem = when {
                !Regex("^[^@\\s]+@[^@\\s]+\\.[^@\\s]+$").matches(e) -> "Indique ton adresse e-mail"
                p.isEmpty() -> "Indique ton mot de passe"
                new && p.length < 8 -> "Choisis un mot de passe d'au moins 8 caractères"
                else -> null
            }
            if (problem != null) { err.text = problem; err.visibility = View.VISIBLE; return }
            err.visibility = View.GONE
            login.isEnabled = false; signup.isEnabled = false
            login.text = "Un instant…"
            AeriaSync.join(a, e, p, new) { msg ->
                pass.setText("")
                if (msg != null) {
                    login.isEnabled = true; signup.isEnabled = true
                    login.text = "Se connecter"
                    err.text = msg; err.visibility = View.VISIBLE
                } else {
                    a.toast(if (new) "Compte créé ✓" else "Connecté ✓")
                    a.hideKeyboard()
                    AeriaSync.startLive(a)
                    SyncJob.plan(a)
                    a.show()
                }
            }
        }
        login = Ui.button(a, "Se connecter", primary = true) { go(false) }
        signup = Ui.button(a, "Créer un compte") { go(true) }
        c.addView(Ui.even(a, 14f, signup, login))
        c.addView(Ui.text(a, "Le mot de passe sert aussi de clé de chiffrement : il ne peut pas être réinitialisé.", 12.5f, 2).apply { layoutParams = Ui.params(a, top = 12f) })
        a.add(c)
    }

    // ------------------------------------------------------------ notifications sur le PC

    private fun notes(box: LinearLayout) {
        val w = PhoneNotes.want(a)
        val rows = mutableListOf(
            switch("Codes reçus", "Un code reçu par SMS ou WhatsApp s'affiche sur le PC, prêt à copier.", w.codes) { on -> turn(on) { PhoneNotes.setCodes(a, it) } },
            switch("Notifications", "Celles des applis choisies, quand tu n'utilises pas le téléphone.", w.notes) { on -> turn(on) { PhoneNotes.setNotes(a, it) } },
        )
        if (w.notes) rows += line("Applis", when (w.apps.size) {
            0 -> "Aucune pour l'instant"
            1 -> "1 appli choisie"
            else -> "${w.apps.size} applis choisies"
        }) { pickApps() }
        // Ce qui manque encore, et rien d'autre.
        if (w.codes || w.notes) {
            if (!PhoneNotes.allowed(a)) rows += line("Accès aux notifications", "Android ne laisse encore rien lire à Aeria.", state(false)) { a.askNoteAccess() }
            if (PhoneNotes.needsRole(a) && !a.isAssistant()) rows += line("Lire aussi les codes des SMS",
                "Android masque ces codes, sauf à l'assistant du téléphone. Sans cela, le PC dira seulement qu'un code est arrivé.") { a.openAssistantSettings() }
        }
        group(box, "Notifications sur le PC", R.drawable.l_monitor, rows)
    }

    /** Première activation : ce qui est lu et où ça va, avant tout accord. */
    private fun turn(on: Boolean, set: (Boolean) -> Unit) {
        if (!on || PhoneNotes.on(a) || PhoneNotes.allowed(a)) return set(on)
        Sheet.confirm(a, "Montrer sur le PC ?",
            "Aeria pourra lire les notifications de ce téléphone, y compris des messages privés et des codes de connexion.\n\n" +
                "Elle n'envoie que ce que tu as choisi ici, à tes PC seulement, chiffré de bout en bout. Le serveur le garde deux minutes au plus, sans l'écrire ni pouvoir le lire.",
            "Continuer") { set(true); a.update(); if (!PhoneNotes.allowed(a)) a.askNoteAccess() }
    }

    private fun pickApps() {
        val all = PhoneNotes.apps(a)
        Sheet.open(a, "Applis à montrer", if (all.isEmpty()) "Une appli apparaît ici après sa première notification."
            else "Une appli absente apparaîtra après sa prochaine notification. Inutile de cocher celles que tu as déjà sur le PC.") { body, close ->
            val on = PhoneNotes.want(a).apps
            for ((pkg, name) in all) body.addView(switch(name, null, pkg in on) { PhoneNotes.setApp(a, pkg, it) })
            body.addView(Ui.button(a, "Fermer") { close() }.apply { layoutParams = Ui.params(a, top = 14f) })
        }
    }

    // ------------------------------------------------------------ téléphone

    private fun phone(box: LinearLayout) {
        val notif = a.notificationsAllowed()
        val exact = Reminders.exactAllowed(a)
        group(box, "Rappels", R.drawable.l_bell, listOf(
            line("Notifications", if (notif) "Autorisées" else "Coupées : les rappels ne sonnent pas", state(notif), tap = if (notif) null else ({ a.askNotificationsNow() })),
            line("À l'heure exacte", if (exact) "Autorisés" else "Android peut les retarder de plusieurs minutes", state(exact), tap = if (exact) null else ({ a.askExact() })),
        ))
        val held = a.isAssistant()
        group(box, "Assistant du téléphone", R.drawable.l_sparkles, listOf(
            line("Assistant par défaut", if (held) "Aeria s'ouvre avec le raccourci assistant du téléphone."
                else "Applis par défaut › Assistant numérique › Aeria. Sur Xiaomi, le raccourci se règle dans Paramètres supplémentaires › Raccourcis gestuels.",
                if (held) state(true) else null) { a.openAssistantSettings() },
            line("Essayer le panneau", "L'ouvre par-dessus cet écran") {
                if (!AeriaInteractionService.showPanel()) a.toast("Le service d'assistant d'Aeria n'est pas actif.")
            },
        ))
    }

    // ------------------------------------------------------------ modèles

    /** Qui répond, et les modèles à télécharger. */
    private fun local(box: LinearLayout) {
        val mode = LocalAssistant.mode(a)
        val modes = listOf("pc" to "PC", "auto" to "Auto", "phone" to "Téléphone")
        val pick = SlideBar(a, modes.map { (_, l) -> Ui.text(a, l, 14f, bold = true).apply { gravity = Gravity.CENTER } }, { i ->
            LocalAssistant.setMode(a, modes[i].first)
            a.content.post { a.update() }
        }) { v, on -> (v as TextView).setTextColor(if (on) accent else a.getColor(R.color.aeria_fg2)) }.apply {
            radius = 11f
            setPadding(dp(3f), dp(3f), dp(3f), dp(3f))
            background = AeriaStyle.round(a, a.getColor(R.color.aeria_hover), 14f)
            layoutParams = Ui.params(a, h = dp(44f), top = 10f)
            select(modes.indexOfFirst { it.first == mode })
        }
        val who = LinearLayout(a).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(13f), 0, dp(13f))
            addView(Ui.text(a, "Qui répond dans l'onglet Aeria", 15.5f))
            addView(pick)
            addView(Ui.text(a, when (mode) {
                "pc" -> "Claude Code, sur ton PC allumé avec Aeria ouverte."
                "auto" -> "Le PC s'il répond dans les 8 secondes, sinon le téléphone. Sans compte ou hors ligne : le téléphone."
                else -> "Toujours le modèle du téléphone."
            } + if (mode != "pc" && LocalModels.selected(a) == null) "\nTélécharge d'abord un modèle ci-dessous." else "", 13f, 1)
                .apply { layoutParams = Ui.params(a, top = 9f) })
        }
        val wifi = LocalModels.wifiOnly(a)
        group(box, "Réponses", R.drawable.l_cpu, listOf(who) + LocalModels.ALL.map { model(it) } +
            switch("Télécharger en Wi-Fi seulement", "Espace libre : ${LocalModels.size(LocalModels.dir(a).usableSpace)}. Modèles de huggingface.co/litert-community.", wifi) { LocalModels.setWifiOnly(a, it) })
    }

    private fun model(md: LocalModels.Model): View {
        val used = LocalModels.selected(a) == md
        val p = LocalModels.progress(a, md) { a.toast(it) }
        val ready = p == null && LocalModels.ready(a, md)
        val end: View? = when {
            p != null -> Ui.link(a, "Annuler") { LocalModels.cancel(a, md); a.update() }
            used -> state(true)
            ready -> Ui.link(a, "Utiliser") { LocalModels.select(a, md); a.update() }
            else -> Ui.iconButton(a, R.drawable.l_download, "Télécharger ${md.name}") { fetch(md) }
        }
        val sub = when {
            p == null -> "${md.about}  ${LocalModels.size(md.bytes)}"
            p.second -> "En attente du Wi-Fi…"
            else -> "${p.first * 100 / md.bytes} % · ${LocalModels.size(p.first)} sur ${LocalModels.size(md.bytes)}"
        }
        val row = line("${md.tier} · ${md.name}", sub, end, tap = if (ready) ({ manage(md, used) }) else null)
        if (p == null) return row
        again()
        return LinearLayout(a).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, 0, 0, dp(12f))
            addView(row)
            addView(bar((p.first * 100 / md.bytes).toInt()))
        }
    }

    private fun fetch(md: LocalModels.Model) {
        val free = LocalModels.dir(a).usableSpace
        if (free < md.bytes + 500_000_000L) return a.toast("Pas assez de place : ${LocalModels.size(free)} libres.")
        Sheet.confirm(a, "Télécharger ${md.name} ?", "${LocalModels.size(md.bytes)}" + (if (LocalModels.wifiOnly(a)) ", en Wi-Fi seulement." else ", données mobiles comprises.") +
            " Il répondra ensuite sans PC ni internet : moins fort que Claude, il sait créer rappels, tâches, notes, alarmes et minuteurs, et chercher dans tes notes.", "Télécharger") {
            LocalModels.download(a, md); a.update()
        }
    }

    private fun manage(md: LocalModels.Model, used: Boolean) {
        Sheet.menu(a, md.name, listOfNotNull(
            if (used) null else Sheet.Item("Utiliser ce modèle", R.drawable.l_check) { LocalModels.select(a, md); a.update() },
            Sheet.Item("Supprimer (libère ${LocalModels.size(md.bytes)})", R.drawable.l_trash, danger = true) { LocalModels.delete(a, md); a.update() },
        ), sub = "Supprimé, il pourra être retéléchargé.")
    }

    // ------------------------------------------------------------ mises à jour

    /** Mises à jour depuis GitHub (Updater). */
    private fun updates(box: LinearLayout) {
        val v = try { a.packageManager.getPackageInfo(a.packageName, 0).versionName } catch (_: Exception) { "" }
        if (Updater.disabled(a)) return group(box, "Mises à jour", R.drawable.l_download, listOf(
            line("Version $v", "Aeria dev, installée depuis le PC : pas de mise à jour automatique. L'appli publiée « Aeria » est une autre appli.")))
        val f = Updater.found(a)
        val p = Updater.progress
        val sub = when {
            p != null && f != null && f.size > 0 -> "Téléchargement de ${f.tag} : ${p * 100 / f.size} %"
            p != null -> "Téléchargement…"
            f != null -> "Nouvelle version : ${f.tag} (${LocalModels.size(f.size)})"
            Updater.checking -> "Recherche…"
            Updater.upToDate -> "Aeria est à jour"
            else -> "Aeria vérifie toute seule toutes les 6 heures"
        }
        val rows = mutableListOf<View>(line("Version $v", sub, if (p != null) null else if (f != null) Ui.button(a, "Installer", primary = true) { Updater.install(a); a.update() }
            else Ui.link(a, "Rechercher") { Updater.check(a, manual = true); a.update() }))
        if (p != null) { rows += bar(if (f != null && f.size > 0) (p * 100 / f.size).toInt() else 0); again() }
        Updater.error?.let { e -> rows += Ui.text(a, e, 13f).apply { setTextColor(AeriaStyle.RED); setPadding(0, dp(10f), 0, dp(10f)) } }
        rows += switch("Versions de développement", "Plus tôt, mais moins sûres. Fichiers de github.com/leocottaz/Aeria, vérifiés avant installation.", Updater.dev(a)) { Updater.setDev(a, it) }
        group(box, "Mises à jour", R.drawable.l_download, rows)
    }
}
