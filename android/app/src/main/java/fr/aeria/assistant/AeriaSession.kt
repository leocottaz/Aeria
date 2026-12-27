package fr.aeria.assistant

import android.app.Dialog
import android.app.assist.AssistStructure
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.service.voice.VoiceInteractionSession
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.Log
import android.view.Gravity
import android.view.KeyEvent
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
import java.util.Calendar

/** Le panneau d'Aeria, affiché par-dessus l'appli en cours. */
class AeriaSession(context: Context) : VoiceInteractionSession(context) {

    private companion object { const val TAG = "Aeria" }

    private lateinit var root: FrameLayout
    private lateinit var panel: GlassLayout
    private lateinit var orb: OrbView
    private lateinit var screenInfo: TextView
    private lateinit var messages: LinearLayout
    private lateinit var scroll: ScrollView
    private lateinit var input: EditText
    /** Ce qu'on peut joindre ou demander d'un appui. */
    private lateinit var chips: LinearLayout
    /** Pastille au-dessus du panneau quand une nouvelle version de l'appli attend (voir `Updater`). */
    private lateinit var updatePill: LinearLayout
    /** Conversation affichée : refaite seulement si elle a changé (une sélection de texte y survit). */
    private var shown: String? = null
    private var closing = false
    /** Joindre le texte de l'écran à la prochaine question. */
    private var withScreen = false
    private val refresh: () -> Unit = { fill(); showUpdate() }
    /** Micro quand le champ est vide ou qu'on écoute, envoi sinon. */
    private lateinit var go: ImageView
    private var speech: android.speech.SpeechRecognizer? = null
    private var listening = false

    /** Texte lu à l'écran (si l'utilisateur l'autorise), pour le futur chat. */
    private var screenText: List<String> = emptyList()
    private var screenApp: String? = null

    override fun onCreateContentView(): View {
        // La fenêtre n'existe pas encore dans onCreate() : getWindow() y renvoie null.
        (window as Dialog?)?.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        Log.i(TAG, "panneau créé")
        val c = context
        fun dp(v: Float) = Ui.dp(c, v)

        orb = OrbView(c)
        screenInfo = Ui.text(c, "", 13.5f, 1)
        val head = LinearLayout(c).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(orb, LinearLayout.LayoutParams(dp(58f), dp(58f)))
            addView(LinearLayout(c).apply {
                orientation = LinearLayout.VERTICAL
                addView(Ui.text(c, greeting()).apply { AeriaStyle.title(this) })
                addView(screenInfo)
            }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f).apply { marginStart = dp(8f); marginEnd = dp(10f) })
            addView(Ui.iconButton(c, R.drawable.l_x, "Fermer") { close() })
        }

        messages = LinearLayout(c).apply {
            orientation = LinearLayout.VERTICAL
            // Un message arrive : on le montre, une fois placé.
            addOnLayoutChangeListener { _, _, top, _, bottom, _, oldTop, _, oldBottom ->
                if (bottom - top != oldBottom - oldTop) scroll.post { scroll.smoothScrollTo(0, height) }
            }
        }
        // La conversation grandit avec son contenu, sans cacher toute l'appli derrière.
        scroll = object : ScrollView(c) {
            override fun onMeasure(w: Int, h: Int) {
                val max = minOf(dp(380f), resources.displayMetrics.heightPixels * 45 / 100)
                val room = if (MeasureSpec.getMode(h) == MeasureSpec.UNSPECIFIED) max else minOf(max, MeasureSpec.getSize(h))
                super.onMeasure(w, MeasureSpec.makeMeasureSpec(room, MeasureSpec.AT_MOST))
            }
        }.apply {
            isVerticalScrollBarEnabled = false
            isVerticalFadingEdgeEnabled = true
            setFadingEdgeLength(dp(18f))
            addView(messages)
        }

        chips = LinearLayout(c)
        val chipRow = HorizontalScrollView(c).apply {
            isHorizontalScrollBarEnabled = false
            isHorizontalFadingEdgeEnabled = true
            setFadingEdgeLength(dp(18f))
            addView(chips)
        }

        input = EditText(c).apply {
            hint = "Demander à Aeria…"
            Ui.cursor(this)
            imeOptions = EditorInfo.IME_ACTION_SEND
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            maxLines = 4
            minHeight = dp(54f)
            textSize = 15.5f
            setTextColor(c.getColor(R.color.aeria_fg))
            setHintTextColor(c.getColor(R.color.aeria_fg3))
            setPadding(dp(20f), dp(14f), dp(8f), dp(14f))
            background = null
        }
        go = ImageView(c).apply {
            setPadding(dp(11f), dp(11f), dp(11f), dp(11f))
            setOnClickListener {
                performHapticFeedback(android.view.HapticFeedbackConstants.CONFIRM)
                if (listening) stopListening() else if (input.text.isBlank()) listen() else submit()
            }
        }
        val composer = LinearLayout(c).apply {
            gravity = Gravity.BOTTOM
            background = AeriaStyle.round(c, c.getColor(R.color.aeria_field), 27f, c.getColor(R.color.aeria_stroke))
            layoutParams = Ui.params(c, top = 12f)
            addView(input, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
            addView(go, LinearLayout.LayoutParams(dp(42f), dp(42f)).apply { setMargins(0, 0, dp(6f), dp(6f)) })
        }

        panel = Ui.sheetCard(c).apply {
            setPadding(dp(16f), dp(10f), dp(16f), dp(16f))
            // Le verre laisse voir ce qu'il y a derrière : ici, cela gênerait la lecture.
            setBackgroundColor(AeriaStyle.solid(c))
            elevation = dp(16f).toFloat()
            isClickable = true
            addView(head)
            addView(scroll, Ui.params(c, top = 4f, weight = 1f))
            addView(chipRow, Ui.params(c, top = 12f))
            addView(composer)
        }
        Ui.drag(panel) { close() }

        updatePill = LinearLayout(c).apply {
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            elevation = dp(16f).toFloat()
            setPadding(dp(14f), dp(10f), dp(16f), dp(10f))
            background = AeriaStyle.round(c, AeriaStyle.solid(c), 20f, c.getColor(R.color.aeria_stroke))
            Ui.press(this)
            setOnClickListener {
                if (Updater.progress == null && Updater.found(context) != null) {
                    // Sans l'autorisation d'installer, Updater ouvre les réglages : on s'efface pour les laisser voir.
                    val ask = !context.packageManager.canRequestPackageInstalls()
                    Updater.install(context)
                    if (ask) panel.postDelayed({ hide() }, 300)
                }
                showUpdate()
            }
        }

        val column = LinearLayout(c).apply {
            orientation = LinearLayout.VERTICAL
            clipChildren = false
            clipToPadding = false
            addView(updatePill, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { gravity = Gravity.CENTER_HORIZONTAL; bottomMargin = dp(10f) })
            addView(panel, Ui.params(c))
        }
        root = FrameLayout(c).apply {
            clipChildren = false
            setBackgroundColor(AeriaStyle.fade(Color.BLACK, 0.35f))
            setOnClickListener { close() }
            addView(column, FrameLayout.LayoutParams(Ui.MATCH, Ui.WRAP, Gravity.BOTTOM))
            // Le panneau remonte au-dessus du clavier et de la barre de navigation
            // (Android 15 dessine bord à bord : SOFT_INPUT_ADJUST_RESIZE ne suffit plus).
            setOnApplyWindowInsetsListener { _, i ->
                val b = i.getInsets(WindowInsets.Type.ime() or WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                column.setPadding(b.left + dp(12f), b.top + dp(12f), b.right + dp(12f), b.bottom + dp(12f))
                i
            }
        }

        input.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, n: Int) {}
            override fun onTextChanged(s: CharSequence?, a: Int, b: Int, n: Int) {}
            override fun afterTextChanged(s: Editable?) = showGo()
        })
        // Taper au clavier coupe la dictée.
        input.setOnClickListener { if (listening) stopListening() }
        input.setOnEditorActionListener { _, actionId, event ->
            val send = actionId == EditorInfo.IME_ACTION_SEND ||
                (event?.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
            if (send) submit()
            send
        }
        showGo()
        return root
    }

    /** Referme en glissant vers le bas. */
    private fun close() {
        if (closing) return
        closing = true
        if (!AeriaStyle.animated()) { finish(); return }
        root.animate().alpha(0f).setDuration(180).start()
        panel.animate().translationY(panel.height.toFloat()).setDuration(200)
            .setInterpolator(android.view.animation.AccelerateInterpolator()).withEndAction { finish() }.start()
    }

    override fun onShow(args: Bundle?, showFlags: Int) {
        super.onShow(args, showFlags)
        Log.i(TAG, "onShow flags=$showFlags")
        closing = false
        // Glisse depuis le bas, comme le dock glisse depuis le haut sur PC.
        fun rise(v: View, wait: Long) {
            v.translationY = Ui.dp(context, 220f).toFloat()
            v.alpha = 0f
            v.animate().translationY(0f).alpha(1f).setStartDelay(wait).setDuration(320)
                .setInterpolator(android.view.animation.DecelerateInterpolator(2f)).start()
        }
        val moves = AeriaStyle.animated()
        root.alpha = 1f
        if (moves) {
            root.alpha = 0f
            root.animate().alpha(1f).setDuration(160).start()
            rise(panel, 0)
        }
        Updater.check(context) // au plus toutes les 6 h ; la pastille apparaît quand la réponse arrive
        showUpdate()
        if (moves && updatePill.visibility == View.VISIBLE) rise(updatePill, 120)
        input.requestFocus()
        // Chaque appel de l'assistant repart d'une conversation vide (questions et réponses effacées partout).
        if (PhoneChat.available(context) && PhoneChat.ordered(context).isNotEmpty()) PhoneChat.reset(context)
        AeriaSync.onChange(refresh)
        AeriaSync.startLive(context)
        LocalAssistant.opener = { i -> runCatching { context.startActivity(i) }.isSuccess.also { if (it) panel.postDelayed({ hide() }, 300) } }
        screenInfo.text = status()
        fill()
        // Dès que l'assistant s'ouvre, on écoute.
        if (AeriaInteractionService.detached(context)) {
            screenInfo.text = "Android a détaché l'assistant : le micro ne m'arrive plus. Ouvre l'appli Aeria, « réglages à finir », pour le réactiver."
        } else if (PhoneChat.available(context) && micAllowed()) listen()
    }

    override fun onHide() {
        super.onHide()
        AeriaSync.offChange(refresh)
        AeriaSync.stopLive()
        LocalAssistant.opener = null
        speech?.destroy()
        speech = null
        listening = false
        finish() // une nouvelle session à chaque raccourci
    }

    // --- Contexte de l'écran (Paramètres › Assistant › « Utiliser le texte de l'écran ») ---

    override fun onHandleAssist(state: AssistState) {
        val structure = state.assistStructure
        Log.i(TAG, "onHandleAssist structure=${structure != null}")
        if (structure == null) {
            if (!listening) screenInfo.text = status()
            return
        }
        val lines = mutableListOf<String>()
        for (i in 0 until structure.windowNodeCount) {
            collectText(structure.getWindowNodeAt(i).rootViewNode, lines)
        }
        screenText = lines
        // Nom lisible de l'appli (« Messages ») plutôt que son paquet.
        screenApp = structure.activityComponent?.packageName?.let { pkg ->
            runCatching { context.packageManager.let { pm -> pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)).toString() } }.getOrDefault(pkg)
        }
        if (!listening) screenInfo.text = status()
        showChips()
    }

    override fun onHandleScreenshot(screenshot: Bitmap?) {}

    private fun status() = when {
        !PhoneChat.available(context) -> "Connecte l'appli Aeria à ton compte, ou télécharge un modèle (Réglages)."
        else -> Bubbles.who(context)
    }

    /** Joindre l'écran, et de quoi commencer tant que rien n'est demandé. */
    private fun showChips() {
        chips.removeAllViews()
        if (screenText.isNotEmpty()) chips.addView(
            Ui.chip(context, if (withScreen) "Écran joint" else "Joindre l'écran", withScreen, if (withScreen) R.drawable.l_check else R.drawable.l_phone) {
                withScreen = !withScreen
                showChips()
            }.apply { contentDescription = "Joindre le texte de l'écran à la question" })
        if (messages.childCount == 0 && PhoneChat.available(context)) {
            chips.addView(Ui.chip(context, "Ma journée", false, R.drawable.l_sun) { ask("Qu'est-ce que j'ai à faire aujourd'hui ?") })
            chips.addView(Ui.chip(context, "Rappel", false, R.drawable.l_bell) { start("Rappelle-moi ") })
            chips.addView(Ui.chip(context, "Tâche", false, R.drawable.l_todo) { start("Ajoute une tâche : ") })
        }
        (chips.parent as View).visibility = if (chips.childCount == 0) View.GONE else View.VISIBLE
    }

    private fun ask(s: String) {
        if (listening) stopListening()
        input.setText(s)
        submit()
    }

    /** Commence une phrase, à finir au clavier. */
    private fun start(s: String) {
        if (listening) stopListening()
        input.setText(s)
        input.setSelection(s.length)
        input.requestFocus()
        context.getSystemService(InputMethodManager::class.java).showSoftInput(input, 0)
    }

    private fun collectText(node: AssistStructure.ViewNode?, out: MutableList<String>) {
        if (node == null) return
        node.text?.toString()?.trim()?.takeIf { it.isNotEmpty() }?.let { out += it }
        for (i in 0 until node.childCount) collectText(node.getChildAt(i), out)
    }

    // --- Chat : même conversation que l'onglet Aeria de l'appli, répondue par le PC ---

    private fun submit() {
        val text = input.text.toString().trim()
        if (text.isEmpty()) return
        if (!PhoneChat.available(context) && LocalAssistant.Actions.quick(text) == null) {
            screenInfo.text = "Connecte l'appli à ton compte, ou télécharge un modèle (Réglages)."
            return
        }
        input.setText("")
        val screen = if (withScreen) screenText.joinToString("\n") else null
        PhoneChat.send(context, text, screen, screenApp)
        withScreen = false
        showChips()
        fill()
    }

    // --- Dictée ---

    private fun micAllowed() =
        context.checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) == android.content.pm.PackageManager.PERMISSION_GRANTED

    private fun showGo() {
        val mic = listening || input.text.isBlank()
        go.setImageResource(if (mic) R.drawable.l_mic else R.drawable.l_up)
        go.contentDescription = if (listening) "Arrêter d'écouter" else if (mic) "Dicter" else "Envoyer"
        val full = listening || !mic
        go.imageTintList = Ui.tint(if (full) Color.WHITE else context.getColor(R.color.aeria_fg2))
        go.background = if (full) AeriaStyle.sendButton(context) else AeriaStyle.circle(context.getColor(R.color.aeria_hover))
    }

    private fun listen() {
        if (!micAllowed()) {
            // Le panneau ne peut pas demander la permission : l'appli s'en charge.
            startAssistantActivity(android.content.Intent(context, MainActivity::class.java).putExtra("mic", true)
                .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
            return
        }
        if (!android.speech.SpeechRecognizer.isRecognitionAvailable(context)) {
            screenInfo.text = "Pas de reconnaissance vocale sur ce téléphone."
            return
        }
        val r = speech ?: android.speech.SpeechRecognizer.createSpeechRecognizer(context).also { speech = it }
        r.setRecognitionListener(object : android.speech.RecognitionListener {
            override fun onReadyForSpeech(p: Bundle?) { screenInfo.text = "Je t'écoute…" }
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(v: Float) {
                // L'orbe et le bouton respirent avec la voix.
                val k = v.coerceIn(0f, 10f) / 10f
                orb.animate().scaleX(1f + 0.16f * k).scaleY(1f + 0.16f * k).setDuration(90).start()
                go.scaleX = 0.86f + 0.14f * k; go.scaleY = go.scaleX
            }
            override fun onBufferReceived(b: ByteArray?) {}
            override fun onEndOfSpeech() {}
            override fun onError(error: Int) {
                done()
                screenInfo.text = when (error) {
                    android.speech.SpeechRecognizer.ERROR_NO_MATCH, android.speech.SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "Je n'ai rien entendu. Touche le micro pour réessayer."
                    android.speech.SpeechRecognizer.ERROR_NETWORK, android.speech.SpeechRecognizer.ERROR_NETWORK_TIMEOUT -> "Dictée impossible : pas de réseau."
                    android.speech.SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "Le micro n'est pas autorisé."
                    else -> status()
                }
            }
            override fun onPartialResults(b: Bundle?) { heard(b)?.let { input.setText(it); input.setSelection(it.length) } }
            override fun onResults(b: Bundle?) {
                done()
                val t = heard(b) ?: return
                input.setText(t)
                screenInfo.text = status()
                submit()
            }
            override fun onEvent(t: Int, b: Bundle?) {}
        })
        val i = android.content.Intent(android.speech.RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(android.speech.RecognizerIntent.EXTRA_LANGUAGE_MODEL, android.speech.RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(android.speech.RecognizerIntent.EXTRA_LANGUAGE, java.util.Locale.getDefault().toLanguageTag())
            .putExtra(android.speech.RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        listening = true
        showGo()
        r.startListening(i)
    }

    private fun heard(b: Bundle?) =
        b?.getStringArrayList(android.speech.SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.trim()?.takeIf { it.isNotEmpty() }

    private fun stopListening() {
        speech?.cancel()
        done()
        screenInfo.text = status()
    }

    private fun done() {
        listening = false
        orb.animate().scaleX(1f).scaleY(1f).setDuration(200).start()
        go.scaleX = 1f; go.scaleY = 1f
        showGo()
    }

    /** Pastille de mise à jour : « Aeria vX est disponible · Mettre à jour », puis la progression du téléchargement. */
    private fun showUpdate() {
        val f = Updater.found(context)
        val p = Updater.progress
        val err = Updater.error
        if (f == null && p == null) { updatePill.visibility = View.GONE; return }
        val accent = AeriaStyle.accent(context)
        val failed = p == null && err != null
        updatePill.removeAllViews()
        updatePill.addView(Ui.icon(context, if (failed) R.drawable.l_alert else R.drawable.l_download, if (failed) AeriaStyle.RED else accent, 17f))
        updatePill.addView(Ui.text(context, when {
            p != null && f != null && f.size > 0 -> "Téléchargement de ${f.tag} : ${p * 100 / f.size} %"
            p != null -> "Téléchargement…"
            failed -> err
            else -> "Aeria ${f?.tag} est disponible"
        }.orEmpty(), 13.5f), LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { marginStart = Ui.dp(context, 9f) })
        if (p == null) updatePill.addView(Ui.text(context, if (failed) "Réessayer" else "Mettre à jour", 13.5f, bold = true).apply { setTextColor(accent) },
            LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { marginStart = Ui.dp(context, 12f) })
        updatePill.visibility = View.VISIBLE
    }

    /** Les derniers échanges de la conversation. */
    private fun fill() {
        val items = PhoneChat.ordered(context).takeLast(6)
        val now = items.joinToString("\n") { it.toString() + PhoneChat.late(it) }
        if (now == shown) return
        shown = now
        Flow.change(messages) {
            messages.removeAllViews()
            Bubbles.fill(context, messages, items)
        }
        showChips()
    }

    private fun greeting(): String {
        val h = Calendar.getInstance().get(Calendar.HOUR_OF_DAY)
        return when (h) {
            in 5..11 -> "Bonjour"
            in 12..17 -> "Bon après-midi"
            else -> "Bonsoir"
        }
    }
}
