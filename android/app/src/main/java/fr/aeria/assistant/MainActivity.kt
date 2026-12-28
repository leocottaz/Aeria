package fr.aeria.assistant

import android.Manifest
import android.app.Activity
import android.app.UiModeManager
import android.app.role.RoleManager
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.SpannableString
import android.text.TextUtils
import android.text.style.ForegroundColorSpan
import android.text.style.StyleSpan
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale

/**
 * L'appli : Aujourd'hui, Tâches, Aeria, Rappels et Notes dans la barre du bas, Réglages en haut. Écrans construits en
 * code avec les briques de `Ui`, posés sur un fond de verre unique (`Backdrop`). Le chat et les réglages ont leur fichier.
 *
 * Un écran est construit une fois (`show`), puis seule sa partie variable est refaite (`update`) : un champ en cours de
 * saisie n'est jamais remplacé sous les doigts.
 */
class MainActivity : Activity() {

    enum class Tab(val label: String, val icon: Int) {
        TODAY("Aujourd'hui", R.drawable.l_sun),
        TODO("Tâches", R.drawable.l_todo),
        CHAT("Aeria", 0),
        REMIND("Rappels", R.drawable.l_bell),
        NOTES("Notes", R.drawable.l_note),
        SETTINGS("Réglages", R.drawable.l_sliders),
    }

    var tab = Tab.TODAY
        private set
    /** Où revenir en quittant les réglages. */
    private var before = Tab.TODAY
    lateinit var content: LinearLayout
        private set
    lateinit var scroll: ScrollView
        private set
    /** Saisie du chat, posée au-dessus de la barre. */
    lateinit var composer: LinearLayout
        private set
    /** Place des boutons propres à l'onglet, en haut à droite. */
    lateinit var action: FrameLayout
        private set
    private lateinit var root: FrameLayout
    private lateinit var col: LinearLayout
    private lateinit var title: TextView
    private lateinit var status: TextView
    private lateinit var dot: View
    private lateinit var back: View
    private lateinit var pc: View
    private lateinit var gear: View
    private lateinit var gearDot: View
    private lateinit var bar: SlideBar
    private lateinit var add: View
    private lateinit var veil: View
    private var snack: View? = null
    private var insetBottom = 0
    private var keyboard = 0
    private var accent = 0

    /** Refait la partie variable de l'écran affiché. */
    var fill: (() -> Unit)? = null
    private val chat = ChatTab(this)
    private val settings = SettingsTab(this)

    /** Dossier de notes affiché : null = toutes. */
    private var folder: String? = null
    private var search = ""
    /** Brouillon de rappel : heure proposée (`draftPick`) ou choisie (`draftDue`), répétition. */
    private var draftText = ""
    private var draftPick = 2
    private var draftDue = 0L
    private var draftRepeat = "none"

    private fun dp(v: Float) = Ui.dp(this, v)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val last = getSharedPreferences("ui", MODE_PRIVATE).getString("onglet", null)
        tab = Tab.entries.firstOrNull { it.name == last && it != Tab.SETTINGS } ?: Tab.TODAY
        if (savedInstanceState?.getBoolean("reglages") == true) tab = Tab.SETTINGS
        Ui.edge(this)
        build()
        handleIntent(intent)
        SyncJob.plan(this)
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putBoolean("reglages", tab == Tab.SETTINGS)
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
        val invite = AeriaSync.invite(uri)
        if (invite == null) {
            Toast.makeText(this, "Lien de jumelage illisible", Toast.LENGTH_LONG).show()
            return
        }
        content.post { askPair(invite) }
    }

    /** Un lien de jumelage peut venir de n'importe où (page web, message) : rien ne change avant l'accord. */
    private fun askPair(a: AeriaSync.Account) {
        val now = AeriaSync.account(this)
        val loss = when {
            now == null -> "Ce qui est déjà sur ce téléphone (tâches, notes, rappels) sera remplacé par les données de ce compte."
            now.space != a.space -> "Ce téléphone quittera son compte actuel, et ses données seront remplacées par celles du nouveau."
            else -> "Ce téléphone est déjà sur ce compte : seul son accès sera renouvelé."
        }
        Sheet.confirm(this, "Jumeler ce téléphone ?", "$loss\n\nContinue seulement si tu viens de scanner le QR code affiché par " +
            "ton dock. Si ce lien vient d'un message ou d'une page web, annule : la personne qui l'a créé pourrait lire tout ce que tu ajoutes.",
            "Jumeler", danger = now?.space != a.space) {
            AeriaSync.pair(this, a)
            Toast.makeText(this, "Téléphone jumelé avec le PC ✓", Toast.LENGTH_LONG).show()
            AeriaSync.stopLive()
            AeriaSync.startLive(this)
            SyncJob.plan(this)
            show()
        }
    }

    private val refresh: () -> Unit = { applyTheme(); update() }

    override fun onResume() {
        super.onResume()
        applyTheme()
        AeriaSync.onChange(refresh)
        if (content.childCount == 0) show() else update()
        AeriaSync.startLive(this)
        // Le service d'assistant peut mettre un instant à se relier au démarrage de l'appli.
        content.postDelayed({ if (!isFinishing) update() }, 1500)
        Reminders.check(this)
        PhoneNotes.wake(this)
        Updater.check(this)
    }

    override fun onPause() {
        super.onPause()
        SwipeRow.moving = false
        AeriaSync.offChange(refresh)
        AeriaSync.stopLive()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        when {
            tab == Tab.SETTINGS -> open(before)
            tab == Tab.NOTES && folder != null -> { folder = null; show() }
            tab != Tab.TODAY -> open(Tab.TODAY)
            else -> @Suppress("DEPRECATION") super.onBackPressed()
        }
    }

    /** Thème choisi sur le PC (clair ou sombre), et son accent. */
    private fun applyTheme() {
        if (accent != 0 && accent != AeriaStyle.accent(this)) return recreate()
        if (Build.VERSION.SDK_INT < 31) return
        val t = AeriaSync.setting(this, "theme")
        val ui = getSharedPreferences("ui", MODE_PRIVATE)
        if (t.isEmpty()) {
            // Plus de thème venu du PC : on suit de nouveau celui du téléphone.
            if (ui.getBoolean("themePc", false)) {
                ui.edit().remove("themePc").apply()
                getSystemService(UiModeManager::class.java)?.setApplicationNightMode(UiModeManager.MODE_NIGHT_AUTO)
            }
            return
        }
        val dark = t != "light"
        if (dark != AeriaStyle.dark(this)) {
            ui.edit().putBoolean("themePc", true).apply()
            getSystemService(UiModeManager::class.java)
                ?.setApplicationNightMode(if (dark) UiModeManager.MODE_NIGHT_YES else UiModeManager.MODE_NIGHT_NO)
        }
    }

    // ------------------------------------------------------------ cadre

    private fun build() {
        accent = AeriaStyle.accent(this)
        root = FrameLayout(this)
        root.addView(Backdrop(this), FrameLayout.LayoutParams(Ui.MATCH, Ui.MATCH))
        col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        root.addView(col, FrameLayout.LayoutParams(Ui.MATCH, Ui.MATCH))

        val head = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(20f), dp(14f), dp(16f), dp(10f))
        }
        back = Ui.iconButton(this, R.drawable.l_back, "Retour") { open(before) }
        head.addView(back, LinearLayout.LayoutParams(dp(42f), dp(42f)).apply { marginEnd = dp(12f) })
        val names = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        title = Ui.text(this, "", 26f, bold = true).apply {
            typeface = android.graphics.Typeface.create(null, 700, false)
            letterSpacing = -0.016f
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        names.addView(title)
        val line = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        dot = View(this)
        line.addView(dot, LinearLayout.LayoutParams(dp(7f), dp(7f)).apply { marginEnd = dp(7f) })
        status = Ui.text(this, "", 13.5f, 1).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }
        line.addView(status)
        names.addView(line)
        head.addView(names, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
        action = FrameLayout(this)
        head.addView(action, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { marginStart = dp(8f) })
        pc = Ui.iconButton(this, R.drawable.l_monitor, "Mon PC") { PcOrders.show(this) }
        head.addView(pc, LinearLayout.LayoutParams(dp(42f), dp(42f)).apply { marginStart = dp(8f) })
        gearDot = View(this).apply { background = AeriaStyle.circle(AeriaStyle.GOLD) }
        gear = FrameLayout(this).apply {
            addView(Ui.iconButton(this@MainActivity, R.drawable.l_sliders, "Réglages") { open(Tab.SETTINGS) }, FrameLayout.LayoutParams(dp(42f), dp(42f)))
            addView(gearDot, FrameLayout.LayoutParams(dp(9f), dp(9f), Gravity.TOP or Gravity.END).apply { topMargin = dp(2f); marginEnd = dp(2f) })
        }
        head.addView(gear, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { marginStart = dp(8f) })
        col.addView(head)

        // Le contenu passe sous la barre flottante et s'efface en haut, sans trait.
        scroll = ScrollView(this).apply {
            isFillViewport = true
            isVerticalScrollBarEnabled = false
            isVerticalFadingEdgeEnabled = true
            setFadingEdgeLength(dp(22f))
            overScrollMode = View.OVER_SCROLL_IF_CONTENT_SCROLLS
        }
        content = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        scroll.addView(content)
        col.addView(scroll, LinearLayout.LayoutParams(Ui.MATCH, 0, 1f))

        add = Ui.iconButton(this, R.drawable.l_plus, "Nouvelle note", glass = false) { newNote() }.apply {
            imageTintList = Ui.tint(0xFFFFFFFF.toInt())
            background = AeriaStyle.sendButton(this@MainActivity)
            setPadding(dp(17f), dp(17f), dp(17f), dp(17f))
            elevation = dp(8f).toFloat()
            outlineSpotShadowColor = this@MainActivity.accent
            outlineAmbientShadowColor = this@MainActivity.accent
        }
        // Le contenu s'éteint sous ce qui flotte.
        val solid = AeriaStyle.solid(this)
        veil = View(this).apply {
            background = android.graphics.drawable.GradientDrawable(android.graphics.drawable.GradientDrawable.Orientation.BOTTOM_TOP,
                intArrayOf(solid, AeriaStyle.fade(solid, 0.85f), AeriaStyle.fade(solid, 0f)))
        }
        root.addView(veil, FrameLayout.LayoutParams(Ui.MATCH, 0, Gravity.BOTTOM))
        root.addView(add, FrameLayout.LayoutParams(dp(58f), dp(58f), Gravity.BOTTOM or Gravity.END).apply { marginEnd = dp(20f) })

        composer = LinearLayout(this).apply { gravity = Gravity.BOTTOM }
        root.addView(composer, FrameLayout.LayoutParams(Ui.MATCH, Ui.WRAP, Gravity.BOTTOM).apply { marginStart = dp(14f); marginEnd = dp(14f) })

        val cells = Tab.entries.filter { it != Tab.SETTINGS }.map { t ->
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER
                contentDescription = t.label
                Ui.press(this)
                if (t == Tab.CHAT) addView(OrbView(this@MainActivity), LinearLayout.LayoutParams(dp(50f), dp(50f)))
                else {
                    addView(Ui.icon(this@MainActivity, t.icon, 0, 22f))
                    addView(TextView(this@MainActivity).apply {
                        text = t.label
                        textSize = 10.5f
                        maxLines = 1
                        setPadding(0, dp(4f), 0, 0)
                    }, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP))
                }
            }
        }
        bar = SlideBar(this, cells, { open(Tab.entries[it]) }) { v, on ->
            val c = if (on) accent else getColor(R.color.aeria_fg2)
            val cell = v as LinearLayout
            (cell.getChildAt(0) as? ImageView)?.imageTintList = Ui.tint(c)
            (cell.getChildAt(1) as? TextView)?.apply {
                setTextColor(c)
                typeface = android.graphics.Typeface.create(null, if (on) 650 else 500, false)
            }
        }.apply {
            radius = 19f
            setPadding(dp(5f), dp(5f), dp(5f), dp(5f))
            background = AeriaStyle.round(this@MainActivity, floating(), 24f, getColor(R.color.aeria_stroke))
            elevation = dp(10f).toFloat()
        }
        root.addView(bar, FrameLayout.LayoutParams(Ui.MATCH, dp(66f), Gravity.BOTTOM).apply { marginStart = dp(14f); marginEnd = dp(14f) })

        root.setOnApplyWindowInsetsListener { _, i ->
            val s = i.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            insetBottom = s.bottom
            val was = keyboard
            keyboard = if (i.isVisible(WindowInsets.Type.ime())) i.getInsets(WindowInsets.Type.ime()).bottom else 0
            col.setPadding(s.left, s.top, s.right, keyboard)
            place()
            // La conversation reste visible au-dessus du clavier.
            if (tab == Tab.CHAT && keyboard > was) scroll.post { scroll.smoothScrollTo(0, content.height) }
            WindowInsets.CONSUMED
        }
        setContentView(root)
    }

    /** Ce qui flotte au-dessus du contenu : opaque, pour rester lisible. */
    fun floating() = AeriaStyle.fade(AeriaStyle.mix(AeriaStyle.solid(this), if (AeriaStyle.dark(this)) 0.93f else 0.4f, 0xFFFFFFFF.toInt()), 1f)

    /** Barre, saisie et bouton « + » suivent le clavier et la barre du système. */
    private fun place() {
        fun low(v: View, m: Int) { (v.layoutParams as FrameLayout.LayoutParams).let { if (it.bottomMargin != m) { it.bottomMargin = m; v.layoutParams = it } } }
        val typing = keyboard > 0
        val base = insetBottom + dp(8f)
        val above = if (typing) keyboard + dp(8f) else base + dp(66f + 10f)
        bar.visibility = if (typing) View.GONE else View.VISIBLE
        low(bar, base)
        veil.layoutParams = veil.layoutParams.apply { height = if (typing) 0 else base + dp(66f) }
        low(composer, above)
        low(add, above + dp(4f))
        snack?.let { low(it, above) }
        composer.visibility = if (tab == Tab.CHAT && composer.childCount > 0) View.VISIBLE else View.GONE
        val under = if (typing) dp(12f) else above
        content.setPadding(dp(16f), dp(6f), dp(16f), under + if (composer.visibility == View.VISIBLE) dp(64f) else if (tab == Tab.NOTES) dp(70f) else dp(6f))
    }

    fun open(t: Tab) {
        if (t == tab) { scroll.smoothScrollTo(0, 0); return }
        if (t == Tab.SETTINGS) before = tab
        folder = null
        search = ""
        tab = t
        if (t != Tab.SETTINGS) getSharedPreferences("ui", MODE_PRIVATE).edit().putString("onglet", t.name).apply()
        hideKeyboard()
        snack?.let { root.removeView(it) }
        snack = null
        show()
        scroll.scrollTo(0, 0)
        for (i in 0 until minOf(content.childCount, 8)) Flow.enter(content.getChildAt(i), i)
    }

    fun hideKeyboard() {
        currentFocus?.clearFocus()
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(root.windowToken, 0)
    }

    /** Construit l'onglet courant. */
    fun show() {
        action.removeAllViews()
        composer.removeAllViews()
        content.removeAllViews()
        fill = null
        when (tab) {
            Tab.TODAY -> today()
            Tab.TODO -> todos()
            Tab.REMIND -> reminders()
            Tab.NOTES -> notes()
            Tab.CHAT -> chat.build()
            Tab.SETTINGS -> settings.build()
        }
        fill?.invoke()
        head()
        place()
    }

    /** Refait ce qui a pu changer, sans toucher aux champs. */
    fun update() {
        if (SwipeRow.moving) return
        head()
        Flow.change(content) { fill?.invoke() }
    }

    private fun head() {
        val account = AeriaSync.account(this)
        title.text = tab.label
        val (problem, color) = when {
            AeriaSync.refused(this) && account == null -> "Accès à la synchro retiré" to AeriaStyle.RED
            account == null -> null to 0
            AeriaSync.online == true -> null to AeriaStyle.GREEN
            AeriaSync.online == false -> "Hors ligne" to AeriaStyle.GOLD
            else -> null to getColor(R.color.aeria_fg3)
        }
        status.text = listOfNotNull(problem, subtitle(account != null)).joinToString(" · ")
        dot.background = AeriaStyle.circle(color)
        dot.visibility = if (color == 0) View.GONE else View.VISIBLE
        val set = tab == Tab.SETTINGS
        back.visibility = if (set) View.VISIBLE else View.GONE
        gear.visibility = if (set) View.GONE else View.VISIBLE
        gearDot.visibility = if (alerts().isEmpty() && Updater.found(this) == null) View.GONE else View.VISIBLE
        pc.visibility = if (account != null && !set) View.VISIBLE else View.GONE
        add.visibility = if (tab == Tab.NOTES) View.VISIBLE else View.GONE
        bar.select(if (set) -1 else tab.ordinal)
    }

    private fun subtitle(account: Boolean): String {
        fun n(k: Int, one: String, many: String) = if (k == 1) "1 $one" else "$k $many"
        return when (tab) {
            Tab.TODAY -> {
                val h = Calendar.getInstance().get(Calendar.HOUR_OF_DAY)
                (if (h < 5) "Bonne nuit" else if (h < 18) "Bonjour" else "Bonsoir") + " · " + SimpleDateFormat("EEE d MMM", Locale.FRENCH).format(System.currentTimeMillis())
            }
            Tab.TODO -> todoList().count { !it.optBoolean("done") }.let { if (it == 0) "Rien à faire" else "$it à faire" }
            Tab.REMIND -> {
                val p = Reminders.pending(this).size
                val u = Reminders.upcoming(this).size
                listOfNotNull(if (p > 0) "$p en attente" else null, if (u > 0) "$u à venir" else if (p == 0) "Aucun prévu" else null).joinToString(" · ")
            }
            Tab.NOTES -> n(AeriaSync.load(this, "notes").length(), "note", "notes") + folders().size.let { if (it > 0) " · " + n(it, "dossier", "dossiers") else "" }
            Tab.CHAT -> chat.who()
            Tab.SETTINGS -> if (account) "Compte connecté" else "Sur ce téléphone seulement"
        }
    }

    fun add(v: View) = content.addView(v)

    fun toast(s: String) = Toast.makeText(this, s, Toast.LENGTH_LONG).show()

    /** Ce qui vient d'être fait, avec de quoi revenir en arrière. */
    private fun undoable(text: String, undo: () -> Unit) {
        snack?.let { root.removeView(it) }
        val v = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(18f), dp(5f), dp(8f), dp(5f))
            background = AeriaStyle.round(this@MainActivity, floating(), 16f, getColor(R.color.aeria_stroke))
            elevation = dp(12f).toFloat()
            addView(Ui.text(this@MainActivity, text, 14f), LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
        }
        fun gone() { if (snack === v) snack = null; v.animate().alpha(0f).setDuration(180).withEndAction { root.removeView(v) }.start() }
        v.addView(Ui.link(this, "Annuler") { undo(); gone() }.apply { setPadding(dp(12f), dp(10f), dp(12f), dp(10f)) })
        snack = v
        root.addView(v, FrameLayout.LayoutParams(Ui.MATCH, Ui.WRAP, Gravity.BOTTOM).apply { marginStart = dp(14f); marginEnd = dp(14f) })
        place()
        Flow.enter(v, 0)
        v.postDelayed({ if (snack === v) gone() }, 5000)
    }

    private fun box() = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; layoutParams = Ui.params(this@MainActivity) }

    /** Champ « ＋ … » du dock : Entrée ajoute, et le champ reste prêt pour la suite. */
    private fun quickAdd(hint: String, glass: Boolean, done: (String) -> Unit): View {
        val f = EditText(this).apply {
            this.hint = hint
            Ui.cursor(this)
            background = null
            inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            imeOptions = EditorInfo.IME_ACTION_DONE
            textSize = 15.5f
            setTextColor(getColor(R.color.aeria_fg))
            setHintTextColor(getColor(R.color.aeria_fg3))
            setPadding(0, 0, 0, 0)
            setOnEditorActionListener { v, _, _ ->
                val t = v.text.toString().trim().split(Regex("\\s+")).joinToString(" ")
                if (t.isEmpty()) hideKeyboard() else { v.text = ""; done(t) }
                true
            }
        }
        return LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16f), 0, dp(14f), 0)
            minimumHeight = dp(52f)
            background = if (glass) AeriaStyle.glass(this@MainActivity, 16f) else AeriaStyle.round(this@MainActivity, getColor(R.color.aeria_hover), 14f)
            layoutParams = Ui.params(this@MainActivity, top = if (glass) 0f else 8f)
            addView(Ui.icon(this@MainActivity, R.drawable.l_plus, accent, 18f))
            addView(f, LinearLayout.LayoutParams(0, dp(52f), 1f).apply { marginStart = dp(12f) })
            setOnClickListener { f.requestFocus() }
        }
    }

    // ------------------------------------------------------------ aujourd'hui

    /** Carte de l'accueil : titre du dock, qui mène à l'onglet, et son contenu. */
    private fun part(icon: Int, label: String, go: () -> Unit): Triple<LinearLayout, LinearLayout, TextView> {
        val count = Ui.text(this, "", 12.5f, 1, bold = true).apply {
            gravity = Gravity.CENTER
            minWidth = dp(26f)
            setPadding(dp(8f), dp(3f), dp(8f), dp(3f))
            background = AeriaStyle.round(this@MainActivity, getColor(R.color.aeria_hover), 13f)
        }
        val rows = box()
        val c = Ui.card(this).apply {
            setPadding(dp(14f), dp(12f), dp(10f), dp(10f))
            val h = Ui.section(this@MainActivity, label, icon, count, top = 0f).apply {
                minimumHeight = dp(30f)
                (count.layoutParams as LinearLayout.LayoutParams).marginEnd = dp(6f)
                Ui.press(this)
                setOnClickListener { go() }
            }
            addView(h)
            addView(rows)
        }
        return Triple(c, rows, count)
    }

    private fun quiet(s: String) = Ui.text(this, s, 14.5f, 2).apply { setPadding(dp(4f), dp(12f), 0, dp(10f)) }

    private fun today() {
        val top = box()
        add(top)
        add(LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16f), 0, dp(16f), 0)
            minimumHeight = dp(52f)
            background = AeriaStyle.glass(this@MainActivity, 26f)
            layoutParams = Ui.params(this@MainActivity)
            addView(Ui.icon(this@MainActivity, R.drawable.l_sparkles, accent, 20f))
            addView(Ui.text(this@MainActivity, "Demander à Aeria…", 15.5f, 2).apply { setPadding(dp(12f), 0, 0, 0) })
            Ui.press(this)
            setOnClickListener { open(Tab.CHAT); chat.focus() }
        })
        val (remind, reminds, remindN) = part(R.drawable.l_bell, "Rappels") { open(Tab.REMIND) }
        val (todo, todos, todoN) = part(R.drawable.l_todo, "À faire") { open(Tab.TODO) }
        todo.addView(quickAdd("Ajouter une tâche…", false) { newTodo(it) }.apply { (layoutParams as LinearLayout.LayoutParams).marginEnd = dp(4f) })
        val rest = box()
        add(remind); add(todo); add(rest)

        fill = {
            top.removeAllViews()
            alertRow()?.let { top.addView(it) }
            reminds.removeAllViews()
            val pending = Reminders.pending(this)
            val next = Reminders.upcoming(this)
            for (r in (pending + next).take(maxOf(3, minOf(pending.size, 5)))) reminds.addView(reminderRow(r, inCard = true))
            if (pending.isEmpty() && next.isEmpty()) reminds.addView(quiet("Aucun rappel prévu."))
            count(remindN, pending.size + next.size)

            todos.removeAllViews()
            val open = openTodos()
            for (t in open.take(5)) todos.addView(todoRow(t, inCard = true))
            if (open.size > 5) todos.addView(Ui.link(this, "Voir les ${open.size} tâches") { open(Tab.TODO) }.apply { gravity = Gravity.START; setPadding(dp(44f), dp(6f), 0, dp(8f)) })
            if (open.isEmpty()) todos.addView(quiet(if (todoList().isEmpty()) "Rien pour l'instant." else "Tout est fait ✓"))
            count(todoN, open.size)

            rest.removeAllViews()
            if (AeriaSync.account(this) != null) {
                val (name, what) = PcOrders.summary(this)
                rest.addView(navRow(R.drawable.l_monitor, name, what) { PcOrders.show(this) }.apply { tag = "pc" })
            }
            val notes = AeriaSync.load(this, "notes").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }.sortedByDescending { it.optLong("updated") }.take(2)
            if (notes.isNotEmpty()) {
                rest.addView(Ui.section(this, "Notes récentes", R.drawable.l_note, Ui.link(this, "Tout voir") { open(Tab.NOTES) }).apply { tag = "notes" })
                rest.addView(grid(notes, null))
            }
        }
    }

    private fun count(v: TextView, n: Int) { v.text = n.toString(); v.visibility = if (n == 0) View.GONE else View.VISIBLE }

    /** Ligne-carte qui mène ailleurs. */
    fun navRow(icon: Int, title: String, sub: String, color: Int = accent, tap: () -> Unit): View = LinearLayout(this).apply {
        gravity = Gravity.CENTER_VERTICAL
        setPadding(dp(14f), dp(12f), dp(14f), dp(12f))
        background = AeriaStyle.glass(this@MainActivity, tint = if (color == accent) null else AeriaStyle.fade(color, 0.16f))
        layoutParams = Ui.params(this@MainActivity, top = 12f)
        addView(Ui.disc(this@MainActivity, icon, color))
        addView(LinearLayout(this@MainActivity).apply {
            orientation = LinearLayout.VERTICAL
            addView(Ui.text(this@MainActivity, title, 15.5f, bold = true).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END })
            addView(Ui.text(this@MainActivity, sub, 13f, 1).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END })
        }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f).apply { marginStart = dp(12f); marginEnd = dp(8f) })
        addView(Ui.icon(this@MainActivity, R.drawable.l_right, getColor(R.color.aeria_fg3)))
        Ui.press(this)
        setOnClickListener { tap() }
    }

    // ------------------------------------------------------------ tâches

    private fun todoList() = AeriaSync.load(this, "todos").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }

    private fun openTodos() = todoList().filter { !it.optBoolean("done") }.sortedWith(compareBy({ !it.optBoolean("star") }, { -it.optLong("created") }))

    private fun editTodos(f: (JSONArray) -> Unit) {
        val a = AeriaSync.load(this, "todos")
        f(a)
        AeriaSync.save(this, "todos", a)
        update()
    }

    private fun todo(a: JSONArray, id: String): JSONObject? =
        (0 until a.length()).mapNotNull { a.optJSONObject(it) }.firstOrNull { it.optString("id") == id }

    private fun newTodo(t: String) = editTodos { a ->
        a.put(JSONObject().put("id", AeriaSync.uid()).put("text", t).put("done", false).put("star", false)
            .put("created", System.currentTimeMillis()).put("doneAt", 0))
    }

    private fun removeTodos(said: String, which: (JSONObject) -> Boolean) {
        val gone = todoList().filter(which)
        editTodos { a -> for (i in a.length() - 1 downTo 0) if (a.optJSONObject(i)?.let(which) == true) a.remove(i) }
        // Nouvel identifiant : la suppression de l'ancien a pu déjà partir vers les autres appareils.
        if (gone.isNotEmpty()) undoable(said) { editTodos { a -> gone.forEach { a.put(it.put("id", AeriaSync.uid())) } } }
    }

    private fun todos() {
        add(quickAdd("Ajouter une tâche…", true) { newTodo(it) })
        val list = box()
        add(list)
        fill = {
            list.removeAllViews()
            val open = openTodos()
            val done = todoList().filter { it.optBoolean("done") }.sortedByDescending { it.optLong("doneAt") }
            for ((i, t) in open.withIndex()) list.addView(todoRow(t).apply { (layoutParams as LinearLayout.LayoutParams).topMargin = dp(if (i == 0) 12f else 8f) })
            if (open.isEmpty()) list.addView(
                if (done.isEmpty()) Ui.empty(this, R.drawable.l_todo, "Rien à faire", "Ajoute une tâche en haut : elle apparaît aussi sur ton PC.")
                else Ui.empty(this, R.drawable.l_check, "Tout est fait", "Profites-en, ou ajoute la suite."))
            if (done.isNotEmpty()) {
                list.addView(Ui.section(this, "Terminées", null, Ui.link(this, "Tout effacer") { removeTodos("Tâches terminées effacées") { it.optBoolean("done") } }).apply { tag = "faites" })
                for (t in done.take(15)) list.addView(todoRow(t).apply { (layoutParams as LinearLayout.LayoutParams).topMargin = dp(8f) })
            }
        }
    }

    private fun todoRow(t: JSONObject, inCard: Boolean = false): View {
        val id = t.optString("id")
        val done = t.optBoolean("done")
        val star = t.optBoolean("star")
        fun toggle(on: Boolean) = editTodos { a -> todo(a, id)?.put("done", on)?.put("doneAt", if (on) System.currentTimeMillis() else 0) }
        val rename = {
            Sheet.ask(this, "Modifier la tâche", t.optString("text"), "Tâche") { s -> editTodos { a -> todo(a, id)?.put("text", s) } }
            Unit
        }
        val starIt = { editTodos { a -> todo(a, id)?.put("star", !star) } }
        val front = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            if (!inCard) background = AeriaStyle.glass(this@MainActivity, 16f, if (star && !done) AeriaStyle.fade(AeriaStyle.GOLD, 0.16f) else null)
            if (done) alpha = 0.62f
            addView(CheckView(this@MainActivity, done) { toggle(it) }, LinearLayout.LayoutParams(dp(48f), dp(50f)).apply { if (inCard) marginStart = dp(-8f) })
            addView(Ui.text(this@MainActivity, t.optString("text"), 15.5f, if (done) 1 else 0).apply {
                typeface = android.graphics.Typeface.create(null, 500, false)
                setPadding(0, dp(12f), 0, dp(12f))
                if (done) paintFlags = paintFlags or android.graphics.Paint.STRIKE_THRU_TEXT_FLAG
            }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
            if (!done) addView(ImageView(this@MainActivity).apply {
                setImageResource(if (star) R.drawable.l_star_full else R.drawable.l_star)
                imageTintList = Ui.tint(if (star) AeriaStyle.GOLD else AeriaStyle.fade(getColor(R.color.aeria_fg3), 0.7f))
                setPadding(dp(13f), dp(13f), dp(13f), dp(13f))
                contentDescription = if (star) "Retirer l'étoile" else "Mettre en avant"
                Ui.press(this)
                setOnClickListener { performHapticFeedback(android.view.HapticFeedbackConstants.CLOCK_TICK); starIt() }
            }, LinearLayout.LayoutParams(dp(44f), dp(44f)))
            setOnClickListener { rename() }
            setOnLongClickListener {
                Sheet.menu(this@MainActivity, t.optString("text"), listOf(
                    Sheet.Item("Modifier", R.drawable.l_pen) { rename() },
                    Sheet.Item(if (star) "Retirer l'étoile" else "Mettre en avant", R.drawable.l_star) { starIt() },
                    Sheet.Item("Supprimer", R.drawable.l_trash, danger = true) { removeTodos("Tâche supprimée") { it.optString("id") == id } },
                ))
                true
            }
        }
        return SwipeRow(this, front, { toggle(!done) }, { removeTodos("Tâche supprimée") { it.optString("id") == id } })
            .apply { tag = "t:$id"; layoutParams = Ui.params(this@MainActivity) }
    }

    // ------------------------------------------------------------ rappels

    /** Heures proposées pour un rappel, « Choisir… » à part. */
    private fun times(now: Long) = listOf("5 min" to now + 5 * 60_000, "15 min" to now + 15 * 60_000) + ShareText.times(now)

    private fun reminders() {
        val more = box().apply { visibility = if (draftText.isBlank()) View.GONE else View.VISIBLE }
        val chips = LinearLayout(this).apply { setPadding(dp(14f), 0, dp(14f), 0) }
        val foot = box().apply { setPadding(dp(14f), 0, dp(14f), dp(14f)) }
        lateinit var field: EditText
        fun options() {
            val now = System.currentTimeMillis()
            val times = times(now)
            if (draftDue < now) draftDue = 0
            if (draftPick >= times.size) draftPick = 2
            chips.removeAllViews()
            for ((i, t) in times.withIndex()) chips.addView(Ui.chip(this, t.first, draftDue == 0L && draftPick == i) { draftPick = i; draftDue = 0; options() })
            chips.addView(Ui.chip(this, if (draftDue > 0) Ui.whenText(draftDue) else "Choisir…", draftDue > 0, R.drawable.l_clock) {
                Ui.pickTime(this, if (draftDue > 0) draftDue else now + 3_600_000) { draftDue = it; options() }
            })
            foot.removeAllViews()
            foot.addView(Ui.even(this, 12f,
                Ui.chip(this, Reminders.REPEATS.first { it.first == draftRepeat }.second, false, R.drawable.l_repeat) {
                    Sheet.menu(this, "Répéter", Reminders.REPEATS.map { (v, l) ->
                        Sheet.Item(l, if (v == draftRepeat) R.drawable.l_check else R.drawable.l_repeat) { draftRepeat = v; options() }
                    })
                }.apply { minimumHeight = dp(46f); background = AeriaStyle.quietButton(this@MainActivity) },
                Ui.button(this, "Ajouter", primary = true) {
                    val s = draftText.trim()
                    if (s.isEmpty()) { field.requestFocus(); return@button }
                    val due = if (draftDue > 0) draftDue else times(System.currentTimeMillis()).let { it.getOrElse(draftPick) { _ -> it[2] } }.second
                    Reminders.add(this, s, due, draftRepeat)
                    askNotifications()
                    draftText = ""; draftDue = 0; draftPick = 2; draftRepeat = "none"
                    field.setText("")
                    hideKeyboard()
                    more.visibility = View.GONE
                    update()
                }))
        }
        val card = Ui.card(this, 0f).apply {
            setPadding(0, 0, 0, 0)
            clipToOutline = true
            val q = quickAdd("Me rappeler de…", false) { field.setText(it); field.setSelection(it.length); hideKeyboard() } as LinearLayout
            q.background = null
            (q.layoutParams as LinearLayout.LayoutParams).topMargin = 0
            field = q.getChildAt(1) as EditText
            addView(q)
            more.addView(HorizontalScrollView(this@MainActivity).apply { isHorizontalScrollBarEnabled = false; addView(chips) })
            more.addView(foot)
            addView(more)
        }
        field.setText(draftText)
        field.setOnFocusChangeListener { _, f -> if (f && more.visibility == View.GONE) { options(); more.visibility = View.VISIBLE; Flow.enter(more, 0) } }
        field.addTextChangedListener(typed { draftText = it })
        options()
        add(card)
        val list = box()
        add(list)
        fill = {
            list.removeAllViews()
            fun group(name: String, rows: List<JSONObject>, end: View? = null) {
                if (rows.isEmpty()) return
                list.addView(Ui.section(this, name, null, end).apply { tag = name })
                for (r in rows) list.addView(reminderRow(r).apply { (layoutParams as LinearLayout.LayoutParams).topMargin = dp(8f) })
            }
            val pending = Reminders.pending(this)
            val next = Reminders.upcoming(this)
            group("Maintenant", pending)
            group("À venir", next)
            if (pending.isEmpty() && next.isEmpty())
                list.addView(Ui.empty(this, R.drawable.l_bell, "Aucun rappel prévu", "Écris-en un en haut : ton téléphone et ton PC te préviendront."))
            val done = Reminders.finished(this)
            group("Terminés", done, Ui.link(this, "Tout effacer") { Reminders.clearFinished(this); update() })
        }
    }

    fun typed(f: (String) -> Unit) = object : android.text.TextWatcher {
        override fun afterTextChanged(s: android.text.Editable?) = f(s.toString())
        override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
        override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
    }

    private fun reminderRow(r: JSONObject, inCard: Boolean = false): View {
        val id = r.optString("id")
        val done = r.optBoolean("done")
        val now = !done && r.optLong("firedAt") > 0
        val due = r.optLong(if (done) "doneAt" else "due")
        val repeat = Reminders.REPEATS.firstOrNull { it.first == r.optString("repeat") && it.first != "none" }?.second?.lowercase()
        val lead = if (done) "" else if (now) "C'est l'heure" else Ui.inText(due)
        val sub = SpannableString(listOfNotNull(lead.ifEmpty { null }, Ui.whenText(due).removePrefix("Aujourd'hui · "), repeat).joinToString(" · ")).apply {
            setSpan(ForegroundColorSpan(accent), 0, lead.length, 0)
            setSpan(StyleSpan(android.graphics.Typeface.BOLD), 0, lead.length, 0)
        }
        val finish = { Reminders.complete(this, id); Reminders.cancelNotification(this, id); update() }
        val remove = {
            Reminders.delete(this, id); Reminders.cancelNotification(this, id); update()
            undoable("Rappel supprimé") { Reminders.restore(this, r); update() }
        }
        val later = { min: Int -> Reminders.snooze(this, id, min); Reminders.cancelNotification(this, id); update() }
        val menu = {
            val tomorrow = ShareText.times(System.currentTimeMillis()).last().second
            Sheet.menu(this, r.optString("text"), (if (done) emptyList() else listOf(
                Sheet.Item("C'est fait", R.drawable.l_check) { finish() },
                Sheet.Item("Dans 10 minutes", R.drawable.l_clock) { later(10) },
                Sheet.Item("Dans 1 heure", R.drawable.l_clock) { later(60) },
                Sheet.Item("Demain à 9 h", R.drawable.l_sun) { later(((tomorrow - System.currentTimeMillis()) / 60_000).toInt()) },
                Sheet.Item("Choisir une heure…", R.drawable.l_clock) {
                    Ui.pickTime(this, maxOf(due, System.currentTimeMillis())) { later(((it - System.currentTimeMillis() + 30_000) / 60_000).toInt().coerceAtLeast(1)) }
                },
            )) + Sheet.Item("Supprimer", R.drawable.l_trash, danger = true) { remove() })
            Unit
        }
        val front = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            if (!inCard) background = AeriaStyle.glass(this@MainActivity, 16f, if (now) AeriaStyle.fade(accent, 0.22f) else null)
            if (done) alpha = 0.62f
            setPadding(if (inCard) 0 else dp(12f), dp(if (inCard) 7f else 10f), 0, dp(if (inCard) 7f else 10f))
            addView(Ui.disc(this@MainActivity, if (now) R.drawable.l_bell else if (done) R.drawable.l_check else R.drawable.l_clock, accent, full = now))
            addView(LinearLayout(this@MainActivity).apply {
                orientation = LinearLayout.VERTICAL
                addView(Ui.text(this@MainActivity, r.optString("text"), 15.5f, if (done) 1 else 0).apply {
                    typeface = android.graphics.Typeface.create(null, 500, false)
                    maxLines = if (inCard) 1 else 3
                    ellipsize = TextUtils.TruncateAt.END
                    if (done) paintFlags = paintFlags or android.graphics.Paint.STRIKE_THRU_TEXT_FLAG
                })
                addView(Ui.text(this@MainActivity, sub, 13f, 1).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END })
            }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f).apply { marginStart = dp(12f) })
            if (now) addView(Ui.link(this@MainActivity, "+10 min") { later(10) })
            if (!done) addView(CheckView(this@MainActivity, false) { finish() }, LinearLayout.LayoutParams(dp(48f), dp(44f)))
            setOnClickListener { menu() }
        }
        return SwipeRow(this, front, if (done) null else finish, remove).apply { tag = "r:$id"; layoutParams = Ui.params(this@MainActivity) }
    }

    // ------------------------------------------------------------ autorisations

    class Alert(val icon: Int, val title: String, val why: String, val run: () -> Unit)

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

    fun askNotificationsNow() {
        if (Build.VERSION.SDK_INT >= 33) ask(Manifest.permission.POST_NOTIFICATIONS, 1)
        else startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
    }

    fun askExact() = startActivity(Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.parse("package:$packageName")))

    /** Accès du lecteur de notifications (`PhoneNotes`) : il ne se donne que dans les réglages d'Android. */
    fun askNoteAccess() {
        val a = this
        // Appli installée hors d'un magasin : Android 13+ peut griser cet interrupteur, sans dire comment le débloquer.
        val grey = if (Build.VERSION.SDK_INT < 33) "" else "\n\nSi l'interrupteur est grisé : « Infos de l'appli » ci-dessous, menu ⋮ en haut, « Autoriser les paramètres restreints », puis réessaie."
        Sheet.open(a, "Accès aux notifications", "Android ouvre la page d'Aeria : active l'interrupteur, puis reviens ici.$grey") { body, close ->
            body.addView(Ui.even(a, 20f,
                Ui.button(a, "Infos de l'appli") { close(); go(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${a.packageName}"))) },
                Ui.button(a, "Ouvrir le réglage", primary = true) {
                    close()
                    val page = Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                        .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, PhoneNotes.me(a).flattenToString())
                    // Page absente de certains téléphones : la liste de toutes les applis.
                    runCatching { startActivity(page) }.onFailure { go(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
                }))
        }
    }

    private fun go(i: Intent) { runCatching { startActivity(i) }.onFailure { toast("Réglage introuvable sur ce téléphone.") } }

    fun isAssistant() = getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_ASSISTANT) == true

    /** Ce qui manque pour que tout marche, une entrée par action à faire. */
    fun alerts(): List<Alert> = buildList {
        val a = this@MainActivity
        if (!notificationsAllowed()) add(Alert(R.drawable.l_bell, "Autoriser les notifications", "Sans elles, les rappels ne sonnent pas.") { askNotificationsNow() })
        if (!Reminders.exactAllowed(a)) add(Alert(R.drawable.l_clock, "Rappels à l'heure exacte", "Sinon, Android peut les retarder de plusieurs minutes.") { askExact() })
        val stay = isAssistant() || LinkService.wanted(a)
        if (stay && Miui.autostart(a) == false) add(Alert(R.drawable.l_repeat, "Démarrage automatique", "Pour qu'Aeria revienne après un nettoyage du téléphone.") {
            Sheet.confirm(a, "Démarrage automatique",
                "Sans lui, le téléphone ne peut pas relancer Aeria après un nettoyage : ce que tu envoies du PC n'arrive plus tout de suite, et le panneau d'assistant s'ouvre mais n'entend plus rien.\n\n" +
                    "Active Aeria dans la liste. Astuce : verrouille aussi Aeria dans les applis récentes (appui long › cadenas) pour qu'un balayage ne la ferme pas.",
                "Ouvrir le réglage", no = "Plus tard") { Miui.openAutostart(a) }
        })
        if (stay && !Miui.batteryFree(a)) add(Alert(R.drawable.l_phone, "Batterie sans restriction", "Pour que le téléphone n'endorme pas Aeria.") { Miui.askBattery(a) })
        if (PhoneNotes.on(a) && !PhoneNotes.allowed(a)) add(Alert(R.drawable.l_monitor, "Accès aux notifications", "Pour les montrer sur le PC.") { askNoteAccess() })
        if (AeriaInteractionService.detached(a)) add(Alert(R.drawable.l_sparkles, "Réactiver l'assistant", "Le panneau s'ouvre, mais n'entend plus rien.") {
            Sheet.confirm(a, "Réactiver l'assistant",
                "Android a détaché le service d'assistant d'Aeria (souvent après un arrêt forcé ou une autorisation changée) : " +
                    "le panneau s'ouvre encore, mais n'entend plus rien.\n\nDans « Assistant numérique », choisis « Aucun », puis de nouveau Aeria.",
                "Ouvrir le réglage", no = "Plus tard") { openAssistantSettings() }
        })
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED)
            add(Alert(R.drawable.l_mic, "Micro pour la dictée", "Pour parler à Aeria au lieu d'écrire.") { ask(Manifest.permission.RECORD_AUDIO, 2) })
        if (LocalAssistant.usable(a) && !LocalTools.contactsAllowed(a))
            add(Alert(R.drawable.l_user, "Contacts pour appels et SMS", "Pour appeler ou écrire à quelqu'un par son nom.") { ask(Manifest.permission.READ_CONTACTS, 3) })
    }

    /** Une seule ligne pour tout ce qui manque ; le détail s'ouvre dans une feuille. */
    fun alertRow(): View? {
        val found = Updater.found(this)
        if (found != null && tab != Tab.SETTINGS) return navRow(R.drawable.l_download, "Mise à jour ${found.tag}", "Une nouvelle version est prête à installer.") { open(Tab.SETTINGS) }
            .apply { tag = "alerte"; (layoutParams as LinearLayout.LayoutParams).apply { topMargin = 0; bottomMargin = dp(12f) } }
        val all = alerts()
        if (all.isEmpty()) return null
        val row = if (all.size == 1) navRow(all[0].icon, all[0].title, all[0].why, AeriaStyle.GOLD) { all[0].run() }
        else navRow(R.drawable.l_alert, "${all.size} réglages à finir", all.joinToString(", ") { it.title.replaceFirstChar(Char::lowercase) }.replaceFirstChar(Char::uppercase), AeriaStyle.GOLD) {
            Sheet.open(this, "Réglages à finir", "Pour qu'Aeria marche au mieux sur ce téléphone.") { body, close ->
                for (x in alerts()) body.addView(navRow(x.icon, x.title, x.why) { close(); x.run() })
            }
        }
        return row.apply { tag = "alerte"; (layoutParams as LinearLayout.LayoutParams).apply { topMargin = 0; bottomMargin = dp(12f) } }
    }

    fun notificationsAllowed() =
        Build.VERSION.SDK_INT < 33 || checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun askNotifications() {
        if (!notificationsAllowed()) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
    }

    override fun onRequestPermissionsResult(code: Int, perms: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(code, perms, results)
        if (code == 2) toast(if (results.firstOrNull() == PackageManager.PERMISSION_GRANTED)
            "Micro autorisé : rappelle l'assistant pour dicter." else "Micro refusé : la dictée restera coupée.")
        update()
    }

    /** Le rôle d'assistant ne peut pas être demandé par une boîte de dialogue :
     *  on ouvre les réglages où l'utilisateur le choisit lui-même. */
    fun openAssistantSettings() {
        for (action in listOf(Settings.ACTION_VOICE_INPUT_SETTINGS, Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS, Settings.ACTION_SETTINGS)) {
            try {
                startActivity(Intent(action))
                return
            } catch (_: ActivityNotFoundException) {
            }
        }
    }

    // ------------------------------------------------------------ notes

    private fun folders() = AeriaSync.load(this, "noteFolders").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }
        .sortedBy { it.optString("name").lowercase() }

    private fun openNote(id: String, new: Boolean = false) =
        startActivity(Intent(this, NoteActivity::class.java).putExtra("id", id).apply { if (new) putExtra("new", true) })

    private fun newNote() {
        val a = AeriaSync.load(this, "notes")
        val id = AeriaSync.uid()
        val n = JSONObject().put("id", id).put("title", "").put("html", "").put("theme", "verre")
            .put("folder", folder ?: "").put("updated", System.currentTimeMillis())
        val b = JSONArray().put(n)
        for (i in 0 until a.length()) b.put(a.get(i))
        AeriaSync.save(this, "notes", b)
        openNote(id, true)
    }

    private fun notes() {
        val all0 = AeriaSync.load(this, "notes").length()
        if (all0 > 0) add(LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16f), 0, dp(16f), 0)
            background = AeriaStyle.glass(this@MainActivity, 24f)
            layoutParams = Ui.params(this@MainActivity).apply { bottomMargin = dp(12f) }
            addView(Ui.icon(this@MainActivity, R.drawable.l_search, getColor(R.color.aeria_fg3)))
            addView(EditText(this@MainActivity).apply {
                hint = "Rechercher une note"
                Ui.cursor(this)
                background = null
                textSize = 15f
                setSingleLine()
                imeOptions = EditorInfo.IME_ACTION_SEARCH
                setTextColor(getColor(R.color.aeria_fg))
                setHintTextColor(getColor(R.color.aeria_fg3))
                setPadding(0, 0, 0, 0)
                setText(search)
                addTextChangedListener(typed { search = it; update() })
                setOnEditorActionListener { _, _, _ -> hideKeyboard(); true }
            }, LinearLayout.LayoutParams(0, dp(48f), 1f).apply { marginStart = dp(12f) })
        })
        val chips = LinearLayout(this).apply { setPadding(dp(16f), 0, dp(8f), 0) }
        add(HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(chips)
            // Les dossiers défilent jusqu'au bord de l'écran.
            layoutParams = Ui.params(this@MainActivity).apply { marginStart = dp(-16f); marginEnd = dp(-16f) }
        })
        val list = box()
        add(list)
        fill = {
            val folders = folders()
            if (folder != null && folders.none { it.optString("id") == folder }) folder = null
            chips.removeAllViews()
            chips.addView(Ui.chip(this, "Toutes", folder == null) { folder = null; update() })
            for (f in folders) {
                val id = f.optString("id")
                chips.addView(Ui.chip(this, f.optString("name").ifBlank { "Sans nom" }, folder == id, R.drawable.l_folder) { folder = id; update() }
                    .apply { setOnLongClickListener { folderMenu(f); true } })
            }
            chips.addView(Ui.chip(this, if (folders.isEmpty()) "Dossier" else "", false, R.drawable.l_folder_plus) {
                Sheet.ask(this, "Nouveau dossier", "", "Nom du dossier", "Créer") { name ->
                    val a = AeriaSync.load(this, "noteFolders")
                    val id = AeriaSync.uid()
                    a.put(JSONObject().put("id", id).put("name", name).put("created", System.currentTimeMillis()))
                    AeriaSync.save(this, "noteFolders", a)
                    folder = id
                    update()
                }
            }.apply { contentDescription = "Nouveau dossier" })

            list.removeAllViews()
            val names = folders.associate { it.optString("id") to it.optString("name") }
            val q = search.trim().lowercase()
            val notes = AeriaSync.load(this, "notes").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }
                .filter { folder == null || it.optString("folder") == folder }
                .filter { q.isEmpty() || q in it.optString("title").lowercase() || q in NoteText.toText(it.optString("html")).lowercase() }
                .sortedByDescending { it.optLong("updated") }
            if (notes.isNotEmpty()) list.addView(grid(notes, if (folder == null) names else null))
            else list.addView(when {
                q.isNotEmpty() -> Ui.empty(this, R.drawable.l_search, "Aucun résultat", "Aucune note ne contient « ${search.trim()} ».")
                folder != null -> Ui.empty(this, R.drawable.l_folder, "Dossier vide", "Appuie sur + pour y écrire une note.")
                else -> Ui.empty(this, R.drawable.l_note, "Aucune note", "Appuie sur + pour écrire la première. Tu la retrouveras sur ton PC.")
            })
        }
    }

    /** Notes sur deux colonnes, chacune posée dans la moins haute. */
    private fun grid(notes: List<JSONObject>, folders: Map<String, String>?): View {
        val cols = List(2) { box() }
        val high = IntArray(2)
        for (n in notes) {
            val preview = NoteText.preview(n.optString("html"), 6)
            val k = if (high[0] <= high[1]) 0 else 1
            high[k] += 4 + minOf(6, preview.lines().sumOf { 1 + it.length / 22 }) + if (n.optString("title").length > 16) 1 else 0
            cols[k].addView(noteCard(n, preview, folders?.get(n.optString("folder"))))
        }
        return LinearLayout(this).apply {
            layoutParams = Ui.params(this@MainActivity)
            cols.forEachIndexed { i, c -> addView(c, LinearLayout.LayoutParams(0, Ui.WRAP, 1f).apply { if (i == 1) marginStart = dp(10f) }) }
        }
    }

    private fun noteCard(n: JSONObject, preview: String, folderName: String?): View = LinearLayout(this).apply {
        val id = n.optString("id")
        orientation = LinearLayout.VERTICAL
        tag = "n:$id"
        setPadding(dp(14f), dp(13f), dp(14f), dp(12f))
        background = NoteThemes.card(this@MainActivity, n.optString("theme"))
        layoutParams = Ui.params(this@MainActivity, top = 10f)
        addView(Ui.text(this@MainActivity, n.optString("title").ifBlank { "Sans titre" }, 15.5f, bold = true).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END })
        if (preview.isNotEmpty()) addView(Ui.text(this@MainActivity, preview, 13.5f, 1).apply { maxLines = 6; ellipsize = TextUtils.TruncateAt.END; setPadding(0, dp(5f), 0, 0) })
        addView(Ui.text(this@MainActivity, listOfNotNull(Ui.dayText(n.optLong("updated")), folderName?.takeIf { it.isNotBlank() }).joinToString(" · "), 12f, 2)
            .apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END; setPadding(0, dp(9f), 0, 0) })
        Ui.press(this)
        setOnClickListener { openNote(id) }
        setOnLongClickListener { noteMenu(n); true }
    }

    private fun noteMenu(n: JSONObject) {
        val id = n.optString("id")
        fun edit(f: (JSONArray, Int) -> Unit) {
            val a = AeriaSync.load(this, "notes")
            (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id }?.let { f(a, it) }
            AeriaSync.save(this, "notes", a)
            update()
        }
        Sheet.menu(this, n.optString("title").ifBlank { "Sans titre" }, listOf(
            Sheet.Item("Ouvrir", R.drawable.l_pen) { openNote(id) },
            Sheet.Item("Ranger dans un dossier", R.drawable.l_folder) {
                fun move(to: String) = edit { a, i -> a.getJSONObject(i).put("folder", to).put("updated", System.currentTimeMillis()) }
                Sheet.menu(this, "Ranger dans…", listOf(Sheet.Item("Aucun dossier", R.drawable.l_x) { move("") }) +
                    folders().map { f -> Sheet.Item(f.optString("name").ifBlank { "Sans nom" }, R.drawable.l_folder) { move(f.optString("id")) } })
            },
            Sheet.Item("Supprimer", R.drawable.l_trash, danger = true) {
                edit { a, i -> a.remove(i) }
                undoable("Note supprimée") {
                    val a = AeriaSync.load(this, "notes")
                    a.put(n.put("id", AeriaSync.uid()))
                    AeriaSync.save(this, "notes", a)
                    update()
                }
            },
        ))
    }

    private fun folderMenu(f: JSONObject) {
        val id = f.optString("id")
        Sheet.menu(this, f.optString("name"), listOf(
            Sheet.Item("Renommer", R.drawable.l_pen) {
                Sheet.ask(this, "Renommer le dossier", f.optString("name"), "Nom du dossier") { name ->
                    val a = AeriaSync.load(this, "noteFolders")
                    for (i in 0 until a.length()) a.optJSONObject(i)?.takeIf { it.optString("id") == id }?.put("name", name)
                    AeriaSync.save(this, "noteFolders", a)
                    update()
                }
            },
            Sheet.Item("Supprimer le dossier", R.drawable.l_trash, danger = true) {
                // Comme le dock : les notes du dossier reviennent à la racine.
                val a = AeriaSync.load(this, "noteFolders")
                (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id }?.let { a.remove(it) }
                AeriaSync.save(this, "noteFolders", a)
                val notes = AeriaSync.load(this, "notes")
                for (i in 0 until notes.length()) notes.optJSONObject(i)?.takeIf { it.optString("folder") == id }
                    ?.put("folder", "")?.put("updated", System.currentTimeMillis())
                AeriaSync.save(this, "notes", notes)
                folder = null
                update()
            },
        ), sub = "Supprimer un dossier garde ses notes.")
    }
}
