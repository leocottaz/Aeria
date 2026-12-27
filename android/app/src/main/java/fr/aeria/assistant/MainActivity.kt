package fr.aeria.assistant

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.app.UiModeManager
import android.app.role.RoleManager
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.util.Calendar

/**
 * L'appli : Tâches, Rappels, Notes (synchronisés avec le dock PC) et Réglages (compte, notifications,
 * assistant). Écrans construits en code avec les briques de `Ui`.
 */
class MainActivity : Activity() {

    private enum class Tab(val label: String, val icon: Int) {
        TODO("Tâches", R.drawable.tab_todo),
        REMIND("Rappels", R.drawable.tab_remind),
        NOTES("Notes", R.drawable.tab_notes),
        CHAT("Aeria", R.drawable.tab_chat),
        SETTINGS("Réglages", R.drawable.tab_settings),
    }

    private var tab = Tab.TODO
    private lateinit var content: LinearLayout
    private lateinit var scroll: ScrollView
    private lateinit var status: TextView
    private lateinit var title: TextView
    private lateinit var dot: View
    private lateinit var action: android.widget.ImageView
    /** Commander le PC (`PcOrders`), avec un compte seulement. */
    private lateinit var pc: android.widget.ImageView
    private lateinit var tabs: LinearLayout
    /** Saisie du chat, fixée au-dessus des onglets. */
    private lateinit var composer: LinearLayout
    /** Dossier de notes affiché : null = toutes. */
    private var folder: String? = null
    /** Brouillon de rappel : échéance et répétition choisies. */
    private var draftDue = 0L
    private var draftRepeat = "none"
    private var draftText = ""
    /** Saisie en cours dans un champ : on ne reconstruit pas l'écran sous les doigts. */
    private var typing = false

    private fun dp(v: Float) = Ui.dp(this, v)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        tab = Tab.entries.getOrNull(getSharedPreferences("ui", MODE_PRIVATE).getInt("tab", 0)) ?: Tab.TODO
        build()
        handleIntent(intent)
        SyncJob.plan(this)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleIntent(intent)
    }

    private fun handleIntent(i: Intent?) {
        if (i?.getStringExtra("tab") == "rappels") open(Tab.REMIND)
        if (i?.getBooleanExtra("mic", false) == true) {
            i.removeExtra("mic")
            if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 2)
            }
        }
        val uri = i?.data ?: return
        if (uri.scheme != "aeria" || uri.host != "pair") return
        setIntent(Intent(this, MainActivity::class.java))
        val ok = AeriaSync.pair(this, uri)
        Toast.makeText(this, if (ok) "Téléphone jumelé avec le PC ✓" else "Lien de jumelage illisible", Toast.LENGTH_LONG).show()
        if (ok) {
            AeriaSync.stopLive()
            AeriaSync.startLive(this)
            SyncJob.plan(this)
        }
        show()
    }

    private val refresh: () -> Unit = {
        applyTheme()
        when {
            tab == Tab.CHAT && chatList != null -> { showStatus(); fillChat() }
            !typing -> show()
            else -> showStatus()
        }
    }

    override fun onResume() {
        super.onResume()
        applyTheme()
        AeriaSync.onChange(refresh)
        show()
        AeriaSync.startLive(this)
        // Le service d'assistant peut mettre un instant à se relier au démarrage de l'appli.
        content.postDelayed({ if (!isFinishing) showAlerts() }, 1500)
        Reminders.check(this)
        Updater.check(this)
    }

    override fun onPause() {
        super.onPause()
        AeriaSync.offChange(refresh)
        AeriaSync.stopLive()
    }

    /** Thème choisi sur le PC (clair ou sombre). */
    private fun applyTheme() {
        val t = AeriaSync.setting(this, "theme")
        if (t.isEmpty() || Build.VERSION.SDK_INT < 31) return
        val dark = t != "light"
        val now = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        if (dark != now) {
            getSystemService(UiModeManager::class.java)
                ?.setApplicationNightMode(if (dark) UiModeManager.MODE_NIGHT_YES else UiModeManager.MODE_NIGHT_NO)
        }
    }

    // ------------------------------------------------------------ cadre

    private fun build() {
        val root = FrameLayout(this).apply {
            setBackgroundColor(getColor(R.color.aeria_fill))
            fitsSystemWindows = true
        }
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        root.addView(col)

        // En-tête : titre de l'onglet, état de la synchro, orbe.
        val head = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(20f), dp(18f), dp(14f), dp(8f))
        }
        val names = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        title = TextView(this).apply {
            textSize = 28f
            typeface = android.graphics.Typeface.create(null, 700, false)
            letterSpacing = -0.01f
            setTextColor(getColor(R.color.aeria_fg))
        }
        names.addView(title)
        val line = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        dot = View(this)
        line.addView(dot, LinearLayout.LayoutParams(dp(7f), dp(7f)).apply { marginEnd = dp(6f) })
        status = Ui.text(this, "", 12.5f, 2)
        line.addView(status)
        names.addView(line, Ui.params(this, top = 2f))
        head.addView(names, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
        action = android.widget.ImageView(this).apply {
            setPadding(dp(9f), dp(9f), dp(9f), dp(9f))
            visibility = View.GONE
        }
        head.addView(action, LinearLayout.LayoutParams(dp(40f), dp(40f)).apply { marginEnd = dp(8f) })
        pc = android.widget.ImageView(this).apply {
            setImageResource(R.drawable.ic_pc)
            setColorFilter(getColor(R.color.aeria_fg2))
            setPadding(dp(10f), dp(10f), dp(10f), dp(10f))
            background = AeriaStyle.circle(getColor(R.color.aeria_hover), getColor(R.color.aeria_stroke), 1)
            contentDescription = "Mon PC"
            setOnClickListener { PcOrders.show(this@MainActivity) }
        }
        head.addView(pc, LinearLayout.LayoutParams(dp(40f), dp(40f)).apply { marginEnd = dp(8f) })
        head.addView(OrbView(this), LinearLayout.LayoutParams(dp(38f), dp(38f)))
        col.addView(head)

        // Ce qui manque (autorisations…) : bulles jaunes sous le titre, une par action à faire.
        alerts = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(dp(16f), 0, dp(16f), dp(6f)) }
        col.addView(android.widget.HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(alerts)
        })

        scroll = ScrollView(this).apply { isFillViewport = true; isVerticalScrollBarEnabled = false }
        content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16f), dp(4f), dp(16f), dp(24f))
        }
        scroll.addView(content)
        col.addView(scroll, LinearLayout.LayoutParams(Ui.MATCH, 0, 1f))

        composer = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.BOTTOM
            setPadding(dp(12f), dp(8f), dp(12f), dp(8f))
            visibility = View.GONE
        }
        col.addView(composer)

        tabs = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(6f), dp(6f), dp(6f), dp(6f))
            background = android.graphics.drawable.LayerDrawable(arrayOf(
                android.graphics.drawable.ColorDrawable(getColor(R.color.aeria_glass_a)),
                android.graphics.drawable.GradientDrawable().apply { setColor(0); setStroke(1, getColor(R.color.aeria_stroke)) },
            )).also { it.setLayerInset(1, -2, 0, -2, -2) }
        }
        for (t in Tab.entries) {
            val cell = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_HORIZONTAL
                setPadding(0, dp(4f), 0, dp(2f))
                setOnClickListener { open(t) }
            }
            cell.addView(android.widget.ImageView(this).apply {
                setImageResource(t.icon)
                setPadding(dp(14f), dp(4f), dp(14f), dp(4f))
            }, LinearLayout.LayoutParams(dp(56f), dp(30f)))
            cell.addView(TextView(this).apply {
                text = t.label
                textSize = 11.5f
                maxLines = 1
                gravity = Gravity.CENTER
                setPadding(0, dp(3f), 0, 0)
            })
            tabs.addView(cell, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
        }
        col.addView(tabs)
        setContentView(root)
    }

    private fun open(t: Tab) {
        if (t != tab) folder = null
        tab = t
        getSharedPreferences("ui", MODE_PRIVATE).edit().putInt("tab", t.ordinal).apply()
        typing = false
        show()
        scroll.scrollTo(0, 0)
    }

    private fun showStatus() {
        val a = AeriaSync.account(this)
        val (text, color) = when {
            AeriaSync.refused(this) && a == null -> "Accès à la synchro retiré" to 0xFFFF7B8A.toInt()
            a == null -> "Sur ce téléphone seulement" to getColor(R.color.aeria_fg3)
            AeriaSync.online == true -> "Synchronisé" to 0xFF34C77B.toInt()
            AeriaSync.online == false -> "Hors ligne" to 0xFFFFA43A.toInt()
            else -> "Connexion…" to getColor(R.color.aeria_fg3)
        }
        status.text = text
        dot.background = AeriaStyle.circle(color)
        pc.visibility = if (a != null) View.VISIBLE else View.GONE
    }

    private fun show() {
        showStatus()
        showAlerts()
        title.text = if (tab == Tab.CHAT) "Aeria" else tab.label
        val accent = AeriaStyle.accent(this)
        for ((i, t) in Tab.entries.withIndex()) {
            val cell = tabs.getChildAt(i) as LinearLayout
            val on = t == tab
            (cell.getChildAt(0) as android.widget.ImageView).apply {
                setColorFilter(if (on) accent else getColor(R.color.aeria_fg2))
                background = if (on) AeriaStyle.round(this@MainActivity, AeriaStyle.fade(accent, 0.18f), 15f) else null
            }
            (cell.getChildAt(1) as TextView).apply {
                setTextColor(if (on) accent else getColor(R.color.aeria_fg2))
                typeface = android.graphics.Typeface.create(null, if (on) 650 else 450, false)
            }
        }
        action.visibility = View.GONE
        composer.visibility = View.GONE
        composer.removeAllViews()
        content.removeAllViews()
        chatList = null
        when (tab) {
            Tab.TODO -> todos()
            Tab.REMIND -> reminders()
            Tab.NOTES -> notes()
            Tab.CHAT -> chat()
            Tab.SETTINGS -> settings()
        }
    }

    private fun add(v: View) = content.addView(v)

    private fun empty(parent: LinearLayout, s: String) = parent.addView(Ui.text(this, s, 14f, 2).apply { setPadding(0, dp(8f), 0, dp(4f)) })

    private fun choose(title: String?, items: List<Pair<String, () -> Unit>>) {
        AlertDialog.Builder(this).apply { if (title != null) setTitle(title) }
            .setItems(items.map { it.first }.toTypedArray()) { _, i -> items[i].second() }
            .show()
    }

    private fun ask(title: String, initial: String, hint: String, ok: (String) -> Unit) {
        val f = Ui.field(this, hint).apply { setText(initial); setSelection(initial.length) }
        val box = FrameLayout(this).apply { setPadding(dp(20f), dp(8f), dp(20f), 0); addView(f) }
        AlertDialog.Builder(this).setTitle(title).setView(box)
            .setPositiveButton("OK") { _, _ -> ok(f.text.toString().trim()) }
            .setNegativeButton("Annuler", null).show()
        f.requestFocus()
    }

    // ------------------------------------------------------------ tâches

    private fun todoList() = AeriaSync.load(this, "todos").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }

    private fun editTodos(f: (JSONArray) -> Unit) {
        val a = AeriaSync.load(this, "todos")
        f(a)
        AeriaSync.save(this, "todos", a)
        show()
    }

    private fun todo(a: JSONArray, id: String): JSONObject? =
        (0 until a.length()).mapNotNull { a.optJSONObject(it) }.firstOrNull { it.optString("id") == id }

    private fun todos() {
        val card = Ui.card(this, 6f)
        val field = Ui.field(this, "Ajouter une tâche…").apply {
            imeOptions = EditorInfo.IME_ACTION_DONE
            setOnFocusChangeListener { _, f -> typing = f }
            setOnEditorActionListener { v, _, _ ->
                val t = v.text.toString().trim().split(Regex("\\s+")).joinToString(" ")
                if (t.isNotEmpty()) {
                    v.text = ""
                    editTodos { a ->
                        a.put(JSONObject().put("id", AeriaSync.uid()).put("text", t).put("done", false).put("star", false)
                            .put("created", System.currentTimeMillis()).put("doneAt", 0))
                    }
                    content.post { (content.getChildAt(0) as? LinearLayout)?.getChildAt(0)?.requestFocus() }
                }
                true
            }
        }
        card.addView(field)
        val all = todoList()
        val open = all.filter { !it.optBoolean("done") }.sortedWith(compareBy({ !it.optBoolean("star") }, { -it.optLong("created") }))
        val done = all.filter { it.optBoolean("done") }.sortedByDescending { it.optLong("doneAt") }
        val list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; layoutParams = Ui.params(this@MainActivity, top = 6f) }
        for (t in open) list.addView(todoRow(t))
        if (open.isEmpty()) empty(list, if (done.isEmpty()) "Aucune tâche pour l'instant." else "Tout est fait ✓")
        card.addView(list)
        add(card)

        if (done.isNotEmpty()) {
            val c2 = Ui.card(this)
            c2.addView(Ui.text(this, "Faites (${done.size})", 13f, 1, bold = true))
            for (t in done.take(10)) c2.addView(todoRow(t))
            c2.addView(Ui.row(this, Ui.button(this, "Effacer les tâches faites") {
                editTodos { a -> for (i in a.length() - 1 downTo 0) if (a.optJSONObject(i)?.optBoolean("done") == true) a.remove(i) }
            }))
            add(c2)
        }
    }

    private fun todoRow(t: JSONObject): View {
        val id = t.optString("id")
        val done = t.optBoolean("done")
        val star = t.optBoolean("star")
        return Ui.item(this, if (done) "●" else if (star) "★" else "○", t.optString("text"), null, muted = done, strike = done,
            onTap = { editTodos { a -> todo(a, id)?.put("done", !done)?.put("doneAt", if (!done) System.currentTimeMillis() else 0) } },
            onLong = {
                choose(t.optString("text"), listOf(
                    (if (star) "Retirer l'étoile" else "Mettre en avant ★") to { editTodos { a -> todo(a, id)?.put("star", !star) } },
                    "Modifier" to {
                        ask("Modifier la tâche", t.optString("text"), "Tâche") { s ->
                            if (s.isNotEmpty()) editTodos { a -> todo(a, id)?.put("text", s) }
                        }
                    },
                    "Supprimer" to { editTodos { a -> (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id }?.let { a.remove(it) } } },
                ))
            })
    }

    // ------------------------------------------------------------ rappels

    private fun defaultDue(): Long = Calendar.getInstance().apply {
        add(Calendar.HOUR_OF_DAY, 1)
        set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
    }.timeInMillis

    private fun reminders() {
        if (draftDue < System.currentTimeMillis()) draftDue = defaultDue()
        val card = Ui.card(this, 6f)
        card.addView(Ui.heading(this, "Nouveau rappel"))
        val field = Ui.field(this, "Me rappeler de…").apply {
            layoutParams = Ui.params(this@MainActivity, top = 10f)
            setText(draftText)
            setOnFocusChangeListener { _, f -> typing = f }
            addTextChangedListener(object : android.text.TextWatcher {
                override fun afterTextChanged(s: android.text.Editable?) { draftText = s.toString() }
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
            })
        }
        card.addView(field)
        val whenBtn = Ui.button(this, Ui.whenText(draftDue)) { pickDate() }
        val repeatBtn = Ui.button(this, Reminders.REPEATS.first { it.first == draftRepeat }.second) {
            choose("Répéter", Reminders.REPEATS.map { (v, l) -> l to { draftRepeat = v; show() } })
        }
        card.addView(Ui.row(this, whenBtn, repeatBtn))
        card.addView(Ui.row(this, Ui.button(this, "Ajouter le rappel", primary = true) {
            val t = draftText.trim()
            if (t.isEmpty()) { field.requestFocus(); return@button }
            Reminders.add(this, t, draftDue, draftRepeat)
            askNotifications()
            Toast.makeText(this, "Rappel ajouté : ${Ui.whenText(draftDue)}", Toast.LENGTH_SHORT).show()
            draftText = ""; draftDue = 0; draftRepeat = "none"; typing = false
            show()
        }, top = 12f))
        add(card)

        val pending = Reminders.pending(this)
        if (pending.isNotEmpty()) {
            val c = Ui.card(this)
            c.addView(Ui.heading(this, "À traiter"))
            for (r in pending) c.addView(reminderRow(r, "!"))
            add(c)
        }
        val up = Reminders.upcoming(this)
        val c = Ui.card(this)
        c.addView(Ui.heading(this, "À venir"))
        for (r in up) c.addView(reminderRow(r, "◷"))
        if (up.isEmpty()) empty(c, "Aucun rappel prévu.")
        add(c)
        val done = Reminders.finished(this)
        if (done.isNotEmpty()) {
            val c3 = Ui.card(this)
            c3.addView(Ui.text(this, "Faits", 13f, 1, bold = true))
            for (r in done) c3.addView(reminderRow(r, "●"))
            c3.addView(Ui.row(this, Ui.button(this, "Effacer les rappels faits") { Reminders.clearFinished(this); show() }))
            add(c3)
        }
    }

    private fun reminderRow(r: JSONObject, mark: String): View {
        val id = r.optString("id")
        val done = r.optBoolean("done")
        val repeat = Reminders.REPEATS.firstOrNull { it.first == r.optString("repeat") && it.first != "none" }?.second?.lowercase()
        val sub = listOfNotNull(Ui.whenText(r.optLong(if (done) "doneAt" else "due")), repeat).joinToString(" · ")
        return Ui.item(this, mark, r.optString("text"), sub, muted = done, strike = done, onTap = {
            val tomorrow = Calendar.getInstance().apply {
                add(Calendar.DAY_OF_MONTH, 1); set(Calendar.HOUR_OF_DAY, 9); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0)
            }
            val actions = mutableListOf<Pair<String, () -> Unit>>()
            if (!done) {
                actions += "Fait ✓" to { Reminders.complete(this, id); Reminders.cancelNotification(this, id); show() }
                actions += "Dans 10 minutes" to { Reminders.snooze(this, id, 10); show() }
                actions += "Dans 1 heure" to { Reminders.snooze(this, id, 60); show() }
                actions += "Demain à 9 h" to {
                    Reminders.snooze(this, id, ((tomorrow.timeInMillis - System.currentTimeMillis()) / 60_000).toInt()); show()
                }
            }
            actions += "Supprimer" to { Reminders.delete(this, id); Reminders.cancelNotification(this, id); show() }
            choose(r.optString("text"), actions)
        })
    }

    private fun pickDate() = Ui.pickTime(this, draftDue) { draftDue = it; show() }

    private lateinit var alerts: LinearLayout

    /** Une autorisation manquante, ou le réglage système qu'il faut ouvrir. */
    private fun ask(perm: String, code: Int) {
        val ui = getSharedPreferences("ui", MODE_PRIVATE)
        val key = "asked_$perm"
        // Refusée deux fois : Android ne redemande plus, on ouvre la fiche de l'appli.
        if (ui.getBoolean(key, false) && !shouldShowRequestPermissionRationale(perm)) {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
        } else {
            ui.edit().putBoolean(key, true).apply()
            requestPermissions(arrayOf(perm), code)
        }
    }

    private fun showAlerts() {
        alerts.removeAllViews()
        fun pill(text: String, mark: String = "⚠", tap: () -> Unit) = alerts.addView(TextView(this).apply {
            this.text = "$mark $text"
            textSize = 13f
            typeface = android.graphics.Typeface.create(null, 600, false)
            setTextColor(0xFF3D2E00.toInt())
            setPadding(dp(12f), dp(7f), dp(12f), dp(7f))
            background = AeriaStyle.round(this@MainActivity, 0xFFFFD54A.toInt(), 16f)
            setOnClickListener { tap() }
        }, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { marginEnd = dp(8f) })
        Updater.found(this)?.let { f -> if (tab != Tab.SETTINGS) pill("Mise à jour ${f.tag}", "↓") { open(Tab.SETTINGS) } }
        if (!notificationsAllowed()) pill("Autoriser les notifications") {
            if (Build.VERSION.SDK_INT >= 33) ask(Manifest.permission.POST_NOTIFICATIONS, 1)
            else startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
        }
        if (!Reminders.exactAllowed(this)) pill("Rappels à l'heure exacte") {
            startActivity(Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.parse("package:$packageName")))
        }
        val held = getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_ASSISTANT) == true
        val stay = held || LinkService.wanted(this)
        if (stay && Miui.autostart(this) == false) pill("Démarrage automatique") {
            AlertDialog.Builder(this).setTitle("Démarrage automatique")
                .setMessage("Sans lui, le téléphone ne peut pas relancer Aeria après un nettoyage : ce que tu envoies du PC n'arrive plus tout de suite, et le panneau d'assistant s'ouvre mais n'entend plus rien.\n\n" +
                    "Active Aeria dans la liste. Astuce : verrouille aussi Aeria dans les applis récentes (appui long › cadenas) pour qu'un balayage ne la ferme pas.")
                .setPositiveButton("Ouvrir le réglage") { _, _ -> Miui.openAutostart(this) }
                .setNegativeButton("Plus tard", null).show()
        }
        if (stay && !Miui.batteryFree(this)) pill("Batterie sans restriction") { Miui.askBattery(this) }
        if (AeriaInteractionService.detached(this)) pill("Réactiver l'assistant") {
            AlertDialog.Builder(this).setTitle("Réactiver l'assistant")
                .setMessage("Android a détaché le service d'assistant d'Aeria (souvent après un arrêt forcé ou une autorisation changée) : " +
                    "le panneau s'ouvre encore, mais n'entend plus rien.\n\nDans « Assistant numérique », choisis « Aucun », puis de nouveau Aeria.")
                .setPositiveButton("Ouvrir le réglage") { _, _ -> openAssistantSettings() }
                .setNegativeButton("Plus tard", null).show()
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) pill("Micro pour la dictée") {
            ask(Manifest.permission.RECORD_AUDIO, 2)
        }
        if (LocalAssistant.usable(this) && !LocalTools.contactsAllowed(this)) pill("Contacts pour appels et SMS") {
            ask(Manifest.permission.READ_CONTACTS, 3)
        }
        (alerts.parent as View).visibility = if (alerts.childCount == 0) View.GONE else View.VISIBLE
    }

    private fun notificationsAllowed() =
        Build.VERSION.SDK_INT < 33 || checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun askNotifications() {
        if (!notificationsAllowed()) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
    }

    override fun onRequestPermissionsResult(code: Int, perms: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(code, perms, results)
        if (code == 2) Toast.makeText(this, if (results.firstOrNull() == PackageManager.PERMISSION_GRANTED)
            "Micro autorisé : rappelle l'assistant pour dicter." else "Micro refusé : la dictée restera coupée.", Toast.LENGTH_LONG).show()
        show()
    }

    // ------------------------------------------------------------ notes

    private fun folders() = AeriaSync.load(this, "noteFolders").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }
        .sortedBy { it.optString("name").lowercase() }

    private fun notes() {
        val folders = folders()
        if (folder != null && folders.none { it.optString("id") == folder }) folder = null
        val chips = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        fun chip(label: String, on: Boolean, long: (() -> Unit)? = null, tap: () -> Unit) = chips.addView(TextView(this).apply {
            text = label
            textSize = 14f
            setPadding(dp(14f), dp(8f), dp(14f), dp(8f))
            setTextColor(if (on) 0xFFFFFFFF.toInt() else getColor(R.color.aeria_fg))
            background = if (on) AeriaStyle.primaryButton(this@MainActivity) else AeriaStyle.quietButton(this@MainActivity)
            setOnClickListener { tap() }
            long?.let { f -> setOnLongClickListener { f(); true } }
        }, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { marginEnd = dp(8f) })
        chip("Toutes", folder == null) { folder = null; show() }
        for (f in folders) {
            val id = f.optString("id")
            chip(f.optString("name").ifBlank { "Sans nom" }, folder == id, long = { folderMenu(f) }) { folder = id; show() }
        }
        chip("＋ Dossier", false) {
            ask("Nouveau dossier", "", "Nom du dossier") { name ->
                if (name.isNotEmpty()) {
                    val a = AeriaSync.load(this, "noteFolders")
                    val id = AeriaSync.uid()
                    a.put(JSONObject().put("id", id).put("name", name).put("created", System.currentTimeMillis()))
                    AeriaSync.save(this, "noteFolders", a)
                    folder = id
                    show()
                }
            }
        }
        add(HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(chips)
            layoutParams = Ui.params(this@MainActivity, top = 6f)
        })
        add(Ui.row(this, Ui.button(this, "Nouvelle note", primary = true) {
            val a = AeriaSync.load(this, "notes")
            val id = AeriaSync.uid()
            val n = JSONObject().put("id", id).put("title", "").put("html", "").put("theme", "verre")
                .put("folder", folder ?: "").put("updated", System.currentTimeMillis())
            val b = JSONArray().put(n)
            for (i in 0 until a.length()) b.put(a.get(i))
            AeriaSync.save(this, "notes", b)
            startActivity(Intent(this, NoteActivity::class.java).putExtra("id", id).putExtra("new", true))
        }, top = 12f))

        val names = folders.associate { it.optString("id") to it.optString("name") }
        val all = AeriaSync.load(this, "notes").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }
            .filter { folder == null || it.optString("folder") == folder }
            .sortedByDescending { it.optLong("updated") }
        for (n in all) add(noteCard(n, if (folder == null) names[n.optString("folder")] else null))
        if (all.isEmpty()) add(Ui.text(this, if (folder == null) "Aucune note pour l'instant." else "Ce dossier est vide.", 14f, 2)
            .apply { setPadding(0, dp(18f), 0, 0) })
    }

    private fun noteCard(n: JSONObject, folderName: String?): View {
        val c = Ui.card(this, 10f)
        val title = n.optString("title").ifBlank { "Sans titre" }
        c.addView(Ui.text(this, title, 16f, bold = true))
        val preview = NoteText.preview(n.optString("html"), 3)
        if (preview.isNotEmpty()) c.addView(Ui.text(this, preview, 14f, 1).apply { maxLines = 3; setPadding(0, dp(4f), 0, 0) })
        val meta = listOfNotNull(Ui.whenText(n.optLong("updated")), folderName?.takeIf { it.isNotBlank() }?.let { "📁 $it" })
        c.addView(Ui.text(this, meta.joinToString(" · "), 12f, 2).apply { setPadding(0, dp(6f), 0, 0) })
        c.isClickable = true
        c.setOnClickListener { startActivity(Intent(this, NoteActivity::class.java).putExtra("id", n.optString("id"))) }
        return c
    }

    private fun folderMenu(f: JSONObject) {
        val id = f.optString("id")
        choose(f.optString("name"), listOf(
            "Renommer" to {
                ask("Renommer le dossier", f.optString("name"), "Nom du dossier") { name ->
                    if (name.isNotEmpty()) {
                        val a = AeriaSync.load(this, "noteFolders")
                        for (i in 0 until a.length()) a.optJSONObject(i)?.takeIf { it.optString("id") == id }?.put("name", name)
                        AeriaSync.save(this, "noteFolders", a)
                        show()
                    }
                }
            },
            "Supprimer le dossier (les notes restent)" to {
                // Comme le dock : les notes du dossier reviennent à la racine.
                val a = AeriaSync.load(this, "noteFolders")
                (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id }?.let { a.remove(it) }
                AeriaSync.save(this, "noteFolders", a)
                val notes = AeriaSync.load(this, "notes")
                for (i in 0 until notes.length()) notes.optJSONObject(i)?.takeIf { it.optString("folder") == id }
                    ?.put("folder", "")?.put("updated", System.currentTimeMillis())
                AeriaSync.save(this, "notes", notes)
                folder = null
                show()
            },
        ))
    }

    // ------------------------------------------------------------ chat

    private fun chat() {
        if (!PhoneChat.available(this)) {
            val c = Ui.card(this, 6f)
            c.addView(Ui.heading(this, "Discuter avec Aeria"))
            c.addView(Ui.text(this, "Deux façons de discuter : par ton PC, où Claude Code répond (connecte ce téléphone au même compte que le PC), " +
                "ou avec un modèle téléchargé sur le téléphone, sans PC ni internet. Les deux se règlent dans l'onglet Réglages.", 14f, 1)
                .apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
            c.addView(Ui.row(this, Ui.button(this, "Aller aux réglages", primary = true) { open(Tab.SETTINGS) }, top = 12f))
            add(c)
            return
        }
        action.apply {
            visibility = View.VISIBLE
            setImageResource(R.drawable.ic_add)
            setColorFilter(getColor(R.color.aeria_fg2))
            background = AeriaStyle.circle(getColor(R.color.aeria_hover), getColor(R.color.aeria_stroke), 1)
            contentDescription = "Nouvelle conversation"
            setOnClickListener {
                if (PhoneChat.ordered(this@MainActivity).isEmpty()) return@setOnClickListener
                AlertDialog.Builder(this@MainActivity).setTitle("Nouvelle conversation ?")
                    .setMessage("La conversation actuelle est effacée, sur tous tes appareils.")
                    .setPositiveButton("Effacer") { _, _ -> PhoneChat.reset(this@MainActivity); fillChat() }
                    .setNegativeButton("Annuler", null).show()
            }
        }
        val list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        chatList = list
        add(list)

        val field = android.widget.EditText(this).apply {
            hint = "Demande à Aeria…"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            maxLines = 5
            minHeight = dp(46f)
            textSize = 15f
            setTextColor(getColor(R.color.aeria_fg))
            setHintTextColor(getColor(R.color.aeria_fg3))
            setPadding(dp(18f), dp(11f), dp(18f), dp(11f))
            background = AeriaStyle.round(this@MainActivity, getColor(R.color.aeria_field), 23f, getColor(R.color.aeria_stroke))
            setText(chatDraft)
            addTextChangedListener(object : android.text.TextWatcher {
                override fun afterTextChanged(s: android.text.Editable?) { chatDraft = s.toString() }
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
            })
        }
        val send = android.widget.ImageView(this).apply {
            setImageResource(R.drawable.ic_send)
            setColorFilter(0xFFFFFFFF.toInt())
            background = AeriaStyle.sendButton(this@MainActivity)
            setPadding(dp(12f), dp(12f), dp(11f), dp(12f))
            contentDescription = "Envoyer"
            setOnClickListener {
                val t = chatDraft.trim()
                if (t.isEmpty()) return@setOnClickListener
                PhoneChat.send(this@MainActivity, t)
                chatDraft = ""
                field.setText("")
                fillChat()
            }
        }
        composer.addView(field, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
        composer.addView(send, LinearLayout.LayoutParams(dp(46f), dp(46f)).apply { marginStart = dp(8f) })
        composer.visibility = View.VISIBLE
        fillChat()
    }

    /** Messages de la conversation affichée ; reconstruits seuls à chaque changement (la saisie reste). */
    private var chatList: LinearLayout? = null
    private var chatDraft = ""

    private fun fillChat() {
        val list = chatList ?: return
        list.removeAllViews()
        val items = PhoneChat.ordered(this)
        if (items.isEmpty()) {
            val hello = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER_HORIZONTAL; setPadding(dp(12f), dp(48f), dp(12f), 0) }
            hello.addView(OrbView(this), LinearLayout.LayoutParams(dp(72f), dp(72f)))
            hello.addView(Ui.text(this, "Que puis-je faire pour toi ?", 19f, bold = true).apply { gravity = Gravity.CENTER; setPadding(0, dp(16f), 0, 0) })
            hello.addView(Ui.text(this, PhoneChat.who(this) + " Demande n'importe quoi, un rappel " +
                "(« demain à 9 h, appeler Paul ») ou une tâche.", 14f, 2).apply { gravity = Gravity.CENTER; setPadding(0, dp(8f), 0, 0) })
            val chips = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER_HORIZONTAL; setPadding(0, dp(18f), 0, 0) }
            for (s in listOf("Qu'est-ce que j'ai à faire aujourd'hui ?", "Rappelle-moi demain à 9 h de…", "Ajoute une tâche : …")) {
                chips.addView(TextView(this).apply {
                    text = s
                    textSize = 13.5f
                    setTextColor(getColor(R.color.aeria_fg2))
                    setPadding(dp(14f), dp(9f), dp(14f), dp(9f))
                    background = AeriaStyle.round(this@MainActivity, getColor(R.color.aeria_hover), 18f, getColor(R.color.aeria_stroke))
                    setOnClickListener {
                        chatDraft = s.removeSuffix("…").removeSuffix(" ")
                        (composer.getChildAt(0) as? android.widget.EditText)?.apply { setText(chatDraft); setSelection(chatDraft.length); requestFocus() }
                    }
                }, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { topMargin = dp(8f) })
            }
            hello.addView(chips)
            list.addView(hello)
            return
        }
        for ((i, m) in items.withIndex()) {
            if (m.optString("role") == "user") {
                list.addView(bubble(m.optString("text"), mine = true, screen = m.optString("screen").isNotEmpty()))
                val answered = items.getOrNull(i + 1)?.optString("role") == "assistant"
                if (!answered && !m.optBoolean("local")) list.addView(Ui.text(this, if (PhoneChat.late(m)) "En attente du PC… (allumé, dock ouvert ?)" else "Envoi au PC…", 12f, 2)
                    .apply { setPadding(dp(6f), dp(8f), 0, 0) })
            } else {
                val state = m.optString("state")
                val text = m.optString("text")
                list.addView(when {
                    state == "error" -> bubble("⚠ $text", mine = false, error = true)
                    text.isEmpty() -> bubble("Aeria réfléchit…", mine = false, faint = true)
                    else -> bubble(text + if (state == "writing") " ▍" else "", mine = false)
                })
                // Réponse écrite par le modèle du téléphone.
                if (m.optString("id").startsWith("l-") && state != "error") list.addView(Ui.text(this, "📱 ${m.optString("by")}", 11.5f, 2)
                    .apply { setPadding(dp(6f), dp(4f), 0, 0) })
            }
        }
        scroll.post { scroll.fullScroll(View.FOCUS_DOWN) }
    }

    private fun bubble(text: String, mine: Boolean, error: Boolean = false, faint: Boolean = false, screen: Boolean = false): View {
        val t = TextView(this).apply {
            this.text = PhoneChat.markdown(text)
            setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 15f)
            setTextIsSelectable(!faint)
            setLineSpacing(dp(3f).toFloat(), 1f)
            setTextColor(when {
                mine -> 0xFFFFFFFF.toInt()
                error -> 0xFFFF7B8A.toInt()
                faint -> getColor(R.color.aeria_fg3)
                else -> getColor(R.color.aeria_fg)
            })
            setPadding(dp(15f), dp(10f), dp(15f), dp(11f))
            background = if (mine) AeriaStyle.userBubble(this@MainActivity) else AeriaStyle.botBubble(this@MainActivity)
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = if (mine) Gravity.END else Gravity.START
            setPadding(if (mine) dp(56f) else 0, dp(10f), if (mine) 0 else dp(36f), 0)
            addView(t, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP))
            if (screen) addView(Ui.text(this@MainActivity, "📱 avec le texte de l'écran", 11.5f, 2).apply { setPadding(0, dp(4f), dp(4f), 0) })
        }
    }

    // ------------------------------------------------------------ réglages

    private fun settings() {
        accountCard()
        val c = Ui.card(this)
        c.addView(Ui.heading(this, "Rappels"))
        val notif = notificationsAllowed()
        val exact = Reminders.exactAllowed(this)
        c.addView(Ui.text(this, (if (notif) "✓ Notifications autorisées" else "✗ Notifications coupées") + "\n" +
            (if (exact) "✓ Rappels à l'heure exacte" else "✗ Rappels à l'heure exacte (« Alarmes et rappels »)"), 14f, 1)
            .apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
        if (!notif) c.addView(Ui.row(this, Ui.button(this, "Autoriser les notifications") {
            startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
        }))
        if (!exact) c.addView(Ui.row(this, Ui.button(this, "Ouvrir « Alarmes et rappels »") {
            startActivity(Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.parse("package:$packageName")))
        }))
        add(c)

        val held = getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_ASSISTANT) == true
        val a = Ui.card(this)
        a.addView(Ui.heading(this, "Assistant"))
        a.addView(Ui.text(this, if (held) "✓ Aeria est l'assistant par défaut : lance-le avec le raccourci du téléphone."
            else "Pour lancer Aeria avec le raccourci assistant : Applis par défaut › Assistant numérique › Aeria. " +
                "Sur Xiaomi, le raccourci se règle dans Paramètres supplémentaires › Raccourcis gestuels.", 14f, 1)
            .apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
        a.addView(Ui.row(this, Ui.button(this, "Choisir l'assistant") { openAssistantSettings() },
            Ui.button(this, "Tester le panneau") {
                if (!AeriaInteractionService.showPanel()) Toast.makeText(this, "Le service d'assistant d'Aeria n'est pas actif.", Toast.LENGTH_LONG).show()
            }))
        add(a)

        localCard()
        updateCard()
    }

    /** Mises à jour depuis GitHub (Updater). */
    private fun updateCard() {
        val c = Ui.card(this)
        c.addView(Ui.heading(this, "Mises à jour"))
        val v = try { packageManager.getPackageInfo(packageName, 0).versionName } catch (_: Exception) { "" }
        if (Updater.disabled(this)) {
            c.addView(Ui.text(this, "Version installée : $v\nAeria dev (installée depuis le PC) : pas de mise à jour automatique. L'appli publiée « Aeria » est une autre appli.", 14f, 1)
                .apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
            add(c)
            return
        }
        val f = Updater.found(this)
        val p = Updater.progress
        val line = when {
            p != null && f != null && f.size > 0 -> "Téléchargement de ${f.tag} : ${p * 100 / f.size} %"
            p != null -> "Téléchargement…"
            f != null -> "Nouvelle version : ${f.tag} (${LocalModels.size(f.size)})."
            Updater.checking -> "Recherche…"
            Updater.upToDate -> "Aeria est à jour."
            else -> "Aeria vérifie toute seule toutes les 6 heures."
        }
        c.addView(Ui.text(this, "Version installée : $v\n$line", 14f, 1).apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
        Updater.error?.let { e ->
            c.addView(Ui.text(this, e, 13f).apply { setTextColor(0xFFFF7B8A.toInt()); layoutParams = Ui.params(this@MainActivity, top = 6f) })
        }
        if (p != null) {
            c.addView(android.widget.ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
                max = 100; progress = if (f != null && f.size > 0) (p * 100 / f.size).toInt() else 0
                progressTintList = android.content.res.ColorStateList.valueOf(AeriaStyle.accent(this@MainActivity))
                layoutParams = Ui.params(this@MainActivity, top = 8f)
            })
            content.postDelayed({ if (tab == Tab.SETTINGS && !typing) show() }, 700)
        } else if (f != null) {
            c.addView(Ui.row(this, Ui.button(this, "Installer ${f.tag}", primary = true) { Updater.install(this); show() }))
        } else {
            c.addView(Ui.row(this, Ui.button(this, "Rechercher") { Updater.check(this, manual = true); show() }))
        }
        val dev = Updater.dev(this)
        c.addView(Ui.row(this, Ui.button(this, if (dev) "✓ Versions de développement" else "Versions stables seulement") {
            Updater.setDev(this, !dev); show()
        }, top = 8f))
        c.addView(Ui.text(this, "Fichiers de github.com/leocottaz/Aeria, vérifiés avant installation. Android demande de confirmer.",
            11.5f, 2).apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
        add(c)
    }

    /** Assistant sur le téléphone : qui répond, et les modèles à télécharger. */
    private fun localCard() {
        val c = Ui.card(this)
        c.addView(Ui.heading(this, "Assistant sur le téléphone"))
        c.addView(Ui.text(this, "Un modèle téléchargé répond sans PC ni internet. Moins fort que Claude, il sait créer rappels, tâches, " +
            "notes, alarmes et minuteurs, et chercher dans tes notes.", 14f, 1).apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })

        c.addView(Ui.text(this, "Qui répond", 13f, 2, bold = true).apply { layoutParams = Ui.params(this@MainActivity, top = 14f) })
        val mode = LocalAssistant.mode(this)
        val modes = listOf("pc" to "PC", "auto" to "Auto", "phone" to "Téléphone")
        c.addView(Ui.row(this, *modes.map { (k, label) ->
            Ui.button(this, label, primary = mode == k) { LocalAssistant.setMode(this, k); show() }
                .apply { layoutParams = LinearLayout.LayoutParams(0, Ui.WRAP, 1f).apply { marginEnd = dp(6f) } }
        }.toTypedArray(), top = 6f))
        c.addView(Ui.text(this, when (mode) {
            "pc" -> "Claude Code, sur ton PC allumé (dock ouvert)."
            "auto" -> "Le PC s'il répond dans les 8 secondes, sinon le téléphone. Sans compte ou hors ligne : le téléphone."
            else -> "Toujours le modèle du téléphone."
        } + if (mode != "pc" && LocalModels.selected(this) == null) "\n⚠ Télécharge d'abord un modèle ci-dessous." else "", 12.5f, 2)
            .apply { layoutParams = Ui.params(this@MainActivity, top = 6f) })

        c.addView(Ui.text(this, "Modèles", 13f, 2, bold = true).apply { layoutParams = Ui.params(this@MainActivity, top = 16f) })
        val chosen = LocalModels.selected(this)
        var busy = false
        for (md in LocalModels.ALL) {
            val box = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(14f), dp(12f), dp(14f), dp(12f))
                val on = chosen == md
                background = AeriaStyle.round(this@MainActivity, if (on) AeriaStyle.fade(AeriaStyle.accent(this@MainActivity), 0.14f)
                    else getColor(R.color.aeria_hover), 14f, if (on) AeriaStyle.fade(AeriaStyle.accent(this@MainActivity), 0.6f) else getColor(R.color.aeria_stroke))
                layoutParams = Ui.params(this@MainActivity, top = 8f)
            }
            box.addView(Ui.text(this, "${md.tier} · ${md.name}", 15f, bold = true))
            box.addView(Ui.text(this, "${md.about}  ${LocalModels.size(md.bytes)}", 12.5f, 2).apply { setPadding(0, dp(2f), 0, 0) })
            val p = LocalModels.progress(this, md) { msg -> Toast.makeText(this, msg, Toast.LENGTH_LONG).show() }
            when {
                p != null -> {
                    busy = true
                    val pct = (p.first * 100 / md.bytes).toInt()
                    box.addView(android.widget.ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
                        max = 100; progress = pct
                        progressTintList = android.content.res.ColorStateList.valueOf(AeriaStyle.accent(this@MainActivity))
                        layoutParams = Ui.params(this@MainActivity, top = 8f)
                    })
                    box.addView(Ui.row(this, Ui.text(this, if (p.second) "En attente du Wi-Fi…"
                        else "$pct % · ${LocalModels.size(p.first)} sur ${LocalModels.size(md.bytes)}", 12.5f, 2)
                        .apply { layoutParams = LinearLayout.LayoutParams(0, Ui.WRAP, 1f) },
                        Ui.button(this, "Annuler") { LocalModels.cancel(this, md); show() }, top = 4f))
                }
                LocalModels.ready(this, md) -> box.addView(Ui.row(this,
                    *listOfNotNull(
                        if (chosen == md) Ui.text(this, "✓ Utilisé", 13.5f, bold = true).apply {
                            setTextColor(AeriaStyle.accent(this@MainActivity))
                            layoutParams = LinearLayout.LayoutParams(0, Ui.WRAP, 1f)
                        } else Ui.button(this, "Utiliser", primary = true) { LocalModels.select(this, md); show() },
                        Ui.button(this, "Supprimer") {
                            AlertDialog.Builder(this).setTitle("Supprimer ${md.name} ?")
                                .setMessage("Libère ${LocalModels.size(md.bytes)}. Tu pourras le retélécharger.")
                                .setPositiveButton("Supprimer") { _, _ -> LocalModels.delete(this, md); show() }
                                .setNegativeButton("Annuler", null).show()
                        },
                    ).toTypedArray(), top = 8f))
                else -> box.addView(Ui.row(this, Ui.button(this, "Télécharger (${LocalModels.size(md.bytes)})") {
                    val free = LocalModels.dir(this).usableSpace
                    if (free < md.bytes + 500_000_000L) {
                        Toast.makeText(this, "Pas assez de place : ${LocalModels.size(free)} libres.", Toast.LENGTH_LONG).show()
                    } else { LocalModels.download(this, md); show() }
                }, top = 8f))
            }
            c.addView(box)
        }
        val wifi = LocalModels.wifiOnly(this)
        c.addView(Ui.row(this, Ui.button(this, if (wifi) "✓ Wi-Fi seulement" else "Wi-Fi ou données mobiles") {
            LocalModels.setWifiOnly(this, !wifi); show()
        }, top = 12f))
        c.addView(Ui.text(this, "Fichiers de huggingface.co/litert-community. Espace libre : ${LocalModels.size(LocalModels.dir(this).usableSpace)}.",
            11.5f, 2).apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
        add(c)
        // Progression : l'écran se redessine tant qu'un téléchargement avance.
        if (busy) content.postDelayed({ if (tab == Tab.SETTINGS && !typing) show() }, 1000)
    }

    private fun accountCard() {
        val c = Ui.card(this, 6f)
        c.addView(Ui.heading(this, "Synchro"))
        val acc = AeriaSync.account(this)
        if (acc != null) {
            val who = if (acc.email.isNotEmpty()) "Connecté à ${acc.email}" else "Jumelé avec le PC par QR code"
            val state = when (AeriaSync.online) {
                true -> "à jour"
                false -> "hors ligne pour l'instant"
                null -> "connexion…"
            }
            c.addView(Ui.text(this, "$who, sur ${acc.host} ($state).\nTâches, rappels, notes, dossiers, thème et accent suivent tes appareils. " +
                "Tout passe chiffré : le serveur ne peut pas le lire.", 14f, 1).apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
            c.addView(Ui.row(this, Ui.button(this, "Synchroniser maintenant") { AeriaSync.syncSoon(this) },
                Ui.button(this, "Se déconnecter") {
                    AlertDialog.Builder(this).setTitle("Se déconnecter ?")
                        .setMessage("Les données restent sur ce téléphone, mais ne suivront plus tes autres appareils. Il disparaît aussi de la liste des appareils du compte.")
                        .setPositiveButton("Se déconnecter") { _, _ ->
                            AeriaSync.stopLive(); AeriaSync.quit(this); SyncJob.plan(this); show()
                        }
                        .setNegativeButton("Annuler", null).show()
                }))
            val instant = LinkService.enabled(this)
            c.addView(Ui.row(this, Ui.button(this, if (instant) "✓ Réception instantanée" else "Réception instantanée") {
                LinkService.setEnabled(this, !instant); show(); showAlerts()
            }))
            c.addView(Ui.text(this, if (instant) "Ce que tu envoies du PC arrive tout de suite, même appli fermée. Android affiche pour cela " +
                "une notification permanente, que tu peux masquer (appui long dessus)."
                else "Appli fermée, ce que tu envoies du PC peut mettre 15 minutes ou plus à arriver.", 12f, 2)
                .apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
            add(c)
            return
        }
        if (AeriaSync.refused(this)) {
            c.addView(Ui.text(this, "Le serveur a retiré l'accès de ce téléphone (compte désactivé ou appareil retiré).", 14f, 1)
                .apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
        }
        c.addView(Ui.text(this, "Connecte-toi avec le compte créé sur le PC (Réglages › Appareils), ou crée-en un. " +
            "Tu peux aussi scanner le QR code « Jumeler un téléphone » du PC.", 14f, 1)
            .apply { layoutParams = Ui.params(this@MainActivity, top = 8f) })
        val email = Ui.field(this, "Adresse e-mail", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS)
            .apply { layoutParams = Ui.params(this@MainActivity, top = 12f); setOnFocusChangeListener { _, f -> typing = f } }
        val pass = Ui.field(this, "Mot de passe", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD)
            .apply { layoutParams = Ui.params(this@MainActivity, top = 8f); setOnFocusChangeListener { _, f -> typing = f } }
        val err = Ui.text(this, "", 13f).apply { setTextColor(0xFFFF7B8A.toInt()); visibility = View.GONE }
        c.addView(email); c.addView(pass); c.addView(err)
        lateinit var login: View
        lateinit var signup: View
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
            (login as TextView).text = "Un instant…"
            AeriaSync.join(this, e, p, new) { msg ->
                pass.setText("")
                typing = false
                if (msg != null) {
                    login.isEnabled = true; signup.isEnabled = true
                    (login as TextView).text = "Se connecter"
                    err.text = msg; err.visibility = View.VISIBLE
                } else {
                    Toast.makeText(this, if (new) "Compte créé ✓" else "Connecté ✓", Toast.LENGTH_SHORT).show()
                    AeriaSync.startLive(this)
                    SyncJob.plan(this)
                    show()
                }
            }
        }
        login = Ui.button(this, "Se connecter", primary = true) { go(false) }
        signup = Ui.button(this, "Créer un compte") { go(true) }
        c.addView(Ui.row(this, login, signup, top = 12f))
        c.addView(Ui.text(this, "Le mot de passe sert aussi de clé de chiffrement : il ne peut pas être réinitialisé.", 12f, 2)
            .apply { layoutParams = Ui.params(this@MainActivity, top = 10f) })
        add(c)
    }

    /** Le rôle d'assistant ne peut pas être demandé par une boîte de dialogue :
     *  on ouvre les réglages où l'utilisateur le choisit lui-même. */
    private fun openAssistantSettings() {
        for (action in listOf(Settings.ACTION_VOICE_INPUT_SETTINGS, Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS, Settings.ACTION_SETTINGS)) {
            try {
                startActivity(Intent(action))
                return
            } catch (_: ActivityNotFoundException) {
            }
        }
    }
}
