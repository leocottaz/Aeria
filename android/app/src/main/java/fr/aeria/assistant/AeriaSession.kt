package fr.aeria.assistant

import android.app.Dialog
import android.app.assist.AssistStructure
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.service.voice.VoiceInteractionSession
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.util.Calendar

/** Le panneau d'Aeria, affiché par-dessus l'appli en cours. */
class AeriaSession(context: Context) : VoiceInteractionSession(context) {

    private companion object { const val TAG = "Aeria" }

    private lateinit var panel: View
    private lateinit var screenInfo: TextView
    private lateinit var messages: LinearLayout
    private lateinit var scroll: ScrollView
    private lateinit var input: EditText
    private lateinit var attach: TextView
    /** Pastille au-dessus du panneau quand une nouvelle version de l'appli attend (voir `Updater`). */
    private lateinit var updatePill: TextView
    /** Joindre le texte de l'écran à la prochaine question. */
    private var withScreen = false
    private val refresh: () -> Unit = { fill(); showUpdate() }
    private lateinit var mic: android.widget.ImageView
    private var speech: android.speech.SpeechRecognizer? = null
    private var listening = false

    /** Texte lu à l'écran (si l'utilisateur l'autorise), pour le futur chat. */
    private var screenText: List<String> = emptyList()
    private var screenApp: String? = null

    override fun onCreateContentView(): View {
        // La fenêtre n'existe pas encore dans onCreate() : getWindow() y renvoie null.
        (window as Dialog?)?.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        Log.i(TAG, "panneau créé")
        val root = layoutInflater.inflate(R.layout.session_panel, null)
        panel = root.findViewById(R.id.panel)
        screenInfo = root.findViewById(R.id.screen_info)
        messages = root.findViewById(R.id.messages)
        scroll = root.findViewById(R.id.scroll)
        input = root.findViewById(R.id.input)

        // Le panneau remonte au-dessus du clavier et de la barre de navigation
        // (Android 15 dessine bord à bord : SOFT_INPUT_ADJUST_RESIZE ne suffit plus).
        val baseMargin = (panel.layoutParams as ViewGroup.MarginLayoutParams).bottomMargin
        root.setOnApplyWindowInsetsListener { _, insets ->
            val bottom = insets.getInsets(WindowInsets.Type.ime() or WindowInsets.Type.navigationBars()).bottom
            panel.layoutParams = (panel.layoutParams as ViewGroup.MarginLayoutParams).apply {
                bottomMargin = baseMargin + bottom
            }
            insets
        }

        root.findViewById<TextView>(R.id.greeting).apply {
            text = greeting()
            AeriaStyle.title(this)
        }
        input.background = AeriaStyle.round(context, context.getColor(R.color.aeria_field), 23f, context.getColor(R.color.aeria_stroke))
        attach = root.findViewById(R.id.attach)
        updatePill = root.findViewById(R.id.update_pill)
        updatePill.background = AeriaStyle.round(context, context.getColor(R.color.aeria_fill), 18f, context.getColor(R.color.aeria_stroke))
        updatePill.setOnClickListener {
            if (Updater.progress == null && Updater.found(context) != null) {
                // Sans l'autorisation d'installer, Updater ouvre les réglages : on s'efface pour les laisser voir.
                val ask = !context.packageManager.canRequestPackageInstalls()
                Updater.install(context)
                if (ask) panel.postDelayed({ hide() }, 300)
            }
            showUpdate()
        }
        attach.setOnClickListener { withScreen = !withScreen; showAttach() }
        root.findViewById<android.widget.ImageView>(R.id.send).apply {
            background = AeriaStyle.sendButton(context)
            setColorFilter(Color.WHITE)
            setOnClickListener { submit() }
        }
        mic = root.findViewById(R.id.mic)
        mic.setOnClickListener { if (listening) stopListening() else listen() }
        showMic()
        // Taper au clavier coupe la dictée.
        input.setOnClickListener { if (listening) stopListening() }
        root.findViewById<View>(R.id.close).setOnClickListener { finish() }
        root.findViewById<View>(R.id.scrim).setOnClickListener { finish() }

        input.setOnEditorActionListener { _, actionId, event ->
            val send = actionId == EditorInfo.IME_ACTION_SEND ||
                (event?.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
            if (send) submit()
            send
        }
        return root
    }

    override fun onShow(args: Bundle?, showFlags: Int) {
        super.onShow(args, showFlags)
        Log.i(TAG, "onShow flags=$showFlags")
        // Glisse depuis le bas, comme le dock glisse depuis le haut sur PC.
        panel.translationY = 600f
        panel.alpha = 0f
        panel.animate().translationY(0f).alpha(1f).setDuration(220).start()
        Updater.check(context) // au plus toutes les 6 h ; la pastille apparaît quand la réponse arrive
        showUpdate()
        if (updatePill.visibility == View.VISIBLE) {
            updatePill.translationY = 600f
            updatePill.alpha = 0f
            updatePill.animate().translationY(0f).alpha(1f).setStartDelay(120).setDuration(260).start()
        }
        input.requestFocus()
        // Chaque appel de l'assistant repart d'une conversation vide (questions et réponses effacées partout).
        if (PhoneChat.available(context) && PhoneChat.ordered(context).isNotEmpty()) PhoneChat.reset(context)
        AeriaSync.onChange(refresh)
        AeriaSync.startLive(context)
        LocalAssistant.opener = { i -> runCatching { context.startActivity(i) }.isSuccess.also { if (it) panel.postDelayed({ hide() }, 300) } }
        fill()
        // Dès que l'assistant s'ouvre, on écoute.
        if (AeriaInteractionService.detached(context)) {
            screenInfo.text = "Android a détaché l'assistant : le micro ne m'arrive plus. Ouvre l'appli Aeria (bulle jaune) pour le réactiver."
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
        showAttach()
    }

    override fun onHandleScreenshot(screenshot: Bitmap?) {}

    private fun status() = when {
        !PhoneChat.available(context) -> "Connecte l'appli Aeria à ton compte, ou télécharge un modèle (Réglages)."
        else -> PhoneChat.who(context)
    }

    private fun showAttach() {
        if (screenText.isEmpty()) { attach.visibility = View.GONE; return }
        attach.visibility = View.VISIBLE
        val accent = AeriaStyle.accent(context)
        attach.text = if (withScreen) "✓  Texte de l'écran joint" else "📱  Joindre le texte de l'écran"
        attach.setTextColor(if (withScreen) Color.WHITE else context.getColor(R.color.aeria_fg2))
        attach.background = if (withScreen) AeriaStyle.round(context, accent, 16f)
            else AeriaStyle.round(context, context.getColor(R.color.aeria_hover), 16f, context.getColor(R.color.aeria_stroke))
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
        showAttach()
        fill()
    }

    // --- Dictée ---

    private fun micAllowed() =
        context.checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) == android.content.pm.PackageManager.PERMISSION_GRANTED

    private fun showMic() {
        val accent = AeriaStyle.accent(context)
        mic.setColorFilter(if (listening) Color.WHITE else context.getColor(R.color.aeria_fg2))
        mic.background = if (listening) AeriaStyle.circle(accent)
            else AeriaStyle.circle(context.getColor(R.color.aeria_hover), context.getColor(R.color.aeria_stroke), 1)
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
                // Le bouton respire avec la voix, sans dépasser sa place (sinon il est rogné).
                val s = 0.84f + (v.coerceIn(0f, 10f) / 10f) * 0.16f
                mic.scaleX = s; mic.scaleY = s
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
        showMic()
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
        mic.scaleX = 1f; mic.scaleY = 1f
        showMic()
    }

    /** Les derniers échanges de la conversation. */
    /** Pastille de mise à jour : « Aeria vX est disponible · Mettre à jour », puis la progression du téléchargement. */
    private fun showUpdate() {
        val f = Updater.found(context)
        val p = Updater.progress
        val err = Updater.error
        if (f == null && p == null) { updatePill.visibility = View.GONE; return }
        val accent = AeriaStyle.accent(context)
        val text = android.text.SpannableStringBuilder()
        when {
            p != null && f != null && f.size > 0 -> text.append("↓  Téléchargement de ${f.tag} : ${p * 100 / f.size} %")
            p != null -> text.append("↓  Téléchargement…")
            err != null -> {
                text.append("⚠  $err  ·  ")
                val at = text.length
                text.append("Réessayer")
                text.setSpan(android.text.style.ForegroundColorSpan(accent), at, text.length, 0)
            }
            else -> {
                text.append("✦  Aeria ${f!!.tag} est disponible  ·  ")
                val at = text.length
                text.append("Mettre à jour")
                text.setSpan(android.text.style.ForegroundColorSpan(accent), at, text.length, 0)
                text.setSpan(android.text.style.StyleSpan(android.graphics.Typeface.BOLD), at, text.length, 0)
            }
        }
        updatePill.text = text
        updatePill.visibility = View.VISIBLE
    }

    private fun fill() {
        messages.removeAllViews()
        val items = PhoneChat.ordered(context).takeLast(6)
        for ((i, m) in items.withIndex()) {
            if (m.optString("role") == "user") {
                addBubble(m.optString("text"), mine = true)
                if (items.getOrNull(i + 1)?.optString("role") != "assistant" && !m.optBoolean("local")) {
                    addBubble(if (PhoneChat.late(m)) "En attente du PC… (allumé, dock ouvert ?)" else "Envoi au PC…", mine = false, faint = true)
                }
            } else {
                val text = m.optString("text")
                when {
                    m.optString("state") == "error" -> addBubble("⚠ $text", mine = false, faint = true)
                    text.isEmpty() -> addBubble("Aeria réfléchit…", mine = false, faint = true)
                    else -> addBubble(text + if (m.optString("state") == "writing") " ▍" else "", mine = false)
                }
            }
        }
    }

    private fun addBubble(text: String, mine: Boolean, faint: Boolean = false) {
        val dp = { v: Int -> TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), context.resources.displayMetrics).toInt() }
        // Comme le dock : bulle d'accent pour l'utilisateur, texte nu pour la réponse.
        val bubble = TextView(context).apply {
            this.text = if (mine) text else PhoneChat.markdown(text)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setLineSpacing(0f, 1.35f)
            setTextIsSelectable(!faint)
            if (mine) {
                setTextColor(Color.WHITE)
                setPadding(dp(14), dp(9), dp(14), dp(9))
                background = AeriaStyle.userBubble(context)
            } else {
                setTextColor(context.getColor(if (faint) R.color.aeria_fg3 else R.color.aeria_fg))
                setPadding(0, dp(4), 0, dp(4))
            }
        }
        val lp = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply {
            gravity = if (mine) Gravity.END else Gravity.START
            topMargin = dp(8)
            if (mine) marginStart = dp(48) else marginEnd = dp(24)
        }
        messages.addView(bubble, lp)
        scroll.post {
            // ScrollView n'a pas de maxHeight : on plafonne la conversation à 360 dp.
            if (scroll.height > dp(360)) {
                scroll.layoutParams = scroll.layoutParams.apply { height = dp(360) }
            }
            scroll.fullScroll(View.FOCUS_DOWN)
        }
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
