package fr.aeria.assistant

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PathMeasure
import android.graphics.RectF
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.animation.DecelerateInterpolator
import android.view.animation.OvershootInterpolator
import android.widget.FrameLayout
import android.widget.LinearLayout
import kotlin.math.abs

/** Case ronde du dock : un appui la remplit, et la coche se trace. */
class CheckView(c: Context, private var on: Boolean, private val toggled: (Boolean) -> Unit) : View(c) {
    private val dp = resources.displayMetrics.density
    private val accent = AeriaStyle.accent(c)
    private val idle = c.getColor(R.color.aeria_fg3)
    private var p = if (on) 1f else 0f
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val tick = Path()
    private val drawn = Path()

    init {
        contentDescription = if (on) "Remettre à faire" else "Marquer comme fait"
        setOnClickListener { flip() }
    }

    /** Coche ou décoche, puis prévient quand l'animation est assez avancée pour qu'on l'ait vue. */
    fun flip() {
        if (!isEnabled) return
        isEnabled = false
        on = !on
        performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        if (!AeriaStyle.animated()) { p = if (on) 1f else 0f; invalidate(); toggled(on); return }
        ValueAnimator.ofFloat(p, if (on) 1f else 0f).apply {
            duration = 260
            addUpdateListener { p = it.animatedValue as Float; invalidate() }
        }.start()
        postDelayed({ toggled(on) }, 330)
    }

    override fun onDraw(c: Canvas) {
        val cx = width / 2f
        val cy = height / 2f
        val r = 11.5f * dp
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = 2 * dp
        paint.color = idle
        c.drawCircle(cx, cy, r - dp, paint)
        if (p <= 0f) return
        paint.style = Paint.Style.FILL
        paint.color = accent
        c.drawCircle(cx, cy, r * OvershootInterpolator(1.6f).getInterpolation((p * 1.4f).coerceAtMost(1f)), paint)
        tick.reset()
        tick.moveTo(cx - 4.6f * dp, cy + 0.3f * dp)
        tick.lineTo(cx - 1.4f * dp, cy + 3.6f * dp)
        tick.lineTo(cx + 5f * dp, cy - 3.4f * dp)
        val m = PathMeasure(tick, false)
        drawn.reset()
        m.getSegment(0f, m.length * ((p - 0.3f) / 0.7f).coerceIn(0f, 1f), drawn, true)
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = 2.2f * dp
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeJoin = Paint.Join.ROUND
        paint.color = 0xFFFFFFFF.toInt()
        c.drawPath(drawn, paint)
    }
}

/** Interrupteur du dock. */
class SwitchView(c: Context, private var on: Boolean, private val changed: (Boolean) -> Unit) : View(c) {
    private val dp = resources.displayMetrics.density
    private val accent = AeriaStyle.accent(c)
    private val off = c.getColor(if (AeriaStyle.dark(c)) R.color.aeria_press else R.color.aeria_fg3)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var p = if (on) 1f else 0f

    init { setOnClickListener { flip() } }

    fun flip() {
        on = !on
        performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        ValueAnimator.ofFloat(p, if (on) 1f else 0f).apply {
            duration = if (AeriaStyle.animated()) 200 else 0
            interpolator = DecelerateInterpolator()
            addUpdateListener { p = it.animatedValue as Float; invalidate() }
        }.start()
        postDelayed({ changed(on) }, 220)
    }

    override fun onMeasure(w: Int, h: Int) = setMeasuredDimension((46 * dp).toInt(), (28 * dp).toInt())

    override fun onDraw(c: Canvas) {
        val h = height.toFloat()
        paint.color = off
        c.drawRoundRect(0f, 0f, width.toFloat(), h, h / 2, h / 2, paint)
        paint.color = AeriaStyle.fade(accent, p)
        c.drawRoundRect(0f, 0f, width.toFloat(), h, h / 2, h / 2, paint)
        paint.color = 0xFFFFFFFF.toInt()
        c.drawCircle(h / 2 + (width - h) * p, h / 2, h / 2 - 3 * dp, paint)
    }
}

/**
 * Choix côte à côte, avec un fond qui glisse jusqu'à celui qu'on prend : barre d'onglets et réglages.
 * `cells` : ce que contient chaque case ; `paint` la colore selon qu'elle est choisie.
 */
class SlideBar(c: Context, private val cells: List<View>, private val pick: (Int) -> Unit, private val color: (View, Boolean) -> Unit) : LinearLayout(c) {
    private val dp = resources.displayMetrics.density
    private val pill = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = AeriaStyle.fade(AeriaStyle.accent(c), 0.2f) }
    private var at = -1
    private var x = 0f
    private var shown = 0f
    private var move: ValueAnimator? = null
    var radius = 16f

    init {
        orientation = HORIZONTAL
        setWillNotDraw(false)
        for ((i, v) in cells.withIndex()) {
            addView(v, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
            v.setOnClickListener { if (i != at) it.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); pick(i) }
        }
    }

    /** `i` = -1 : aucune case. */
    fun select(i: Int) {
        val first = at == -1 && shown == 0f
        for ((k, v) in cells.withIndex()) color(v, k == i)
        if (i == at) return
        at = i
        move?.cancel()
        val (x0, s0) = (if (first) i.toFloat() else x) to shown
        val x1 = if (i < 0) x0 else i.toFloat()
        val s1 = if (i < 0) 0f else 1f
        if (first || !AeriaStyle.animated()) { x = x1; shown = s1; invalidate(); return }
        move = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 320
            interpolator = DecelerateInterpolator(2.2f)
            addUpdateListener { val t = it.animatedValue as Float; x = x0 + (x1 - x0) * t; shown = s0 + (s1 - s0) * t; invalidate() }
            start()
        }
    }

    override fun onDraw(c: Canvas) {
        super.onDraw(c)
        if (shown <= 0f || cells.isEmpty()) return
        val w = (width - paddingLeft - paddingRight).toFloat() / cells.size
        val l = paddingLeft + w * x
        pill.alpha = (0.2f * shown * 255).toInt()
        c.drawRoundRect(l + 2 * dp, paddingTop.toFloat(), l + w - 2 * dp, (height - paddingBottom).toFloat(), radius * dp, radius * dp, pill)
    }
}

/** Ligne qu'on glisse : vers la droite pour `right`, vers la gauche pour `left` (supprimer). */
class SwipeRow(c: Context, private val front: View, private val right: (() -> Unit)?, private val left: (() -> Unit)?) : FrameLayout(c) {
    private val dp = resources.displayMetrics.density
    private val slop = ViewConfiguration.get(c).scaledTouchSlop
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val box = RectF()
    private val done = c.getDrawable(R.drawable.l_check)!!.mutate().apply { setTint(0xFFFFFFFF.toInt()) }
    private val bin = c.getDrawable(R.drawable.l_trash)!!.mutate().apply { setTint(0xFFFFFFFF.toInt()) }
    private var x0 = 0f
    private var y0 = 0f
    private var speed: VelocityTracker? = null
    private var armed = false

    init {
        setWillNotDraw(false)
        addView(front, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    private fun allowed(dx: Float) = if (dx > 0) right != null else left != null

    override fun onInterceptTouchEvent(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> { x0 = e.x; y0 = e.y }
            MotionEvent.ACTION_MOVE -> {
                val dx = e.x - x0
                if (abs(dx) > slop * 1.5f && abs(dx) > 2 * abs(e.y - y0) && allowed(dx)) {
                    x0 = e.x
                    moving = true
                    parent.requestDisallowInterceptTouchEvent(true)
                    return true
                }
            }
        }
        return false
    }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        val v = speed ?: VelocityTracker.obtain().also { speed = it }
        v.addMovement(e)
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> return true
            MotionEvent.ACTION_MOVE -> if (moving) {
                val dx = e.x - x0
                front.translationX = if (allowed(dx)) dx else 0f
                val far = abs(front.translationX) > width * 0.35f
                if (far != armed) { armed = far; performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK) }
                invalidate()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                v.computeCurrentVelocity(1000)
                val dx = front.translationX
                val fast = abs(v.xVelocity) > 1400 * dp / 2 && v.xVelocity * dx > 0 && abs(dx) > 40 * dp
                v.recycle(); speed = null
                val go = e.actionMasked == MotionEvent.ACTION_UP && (armed || fast)
                moving = false
                armed = false
                front.animate().translationX(if (go) (if (dx > 0) width.toFloat() else -width.toFloat()) else 0f)
                    .setDuration(if (go) 160 else 240).setInterpolator(DecelerateInterpolator())
                    .setUpdateListener { invalidate() }
                    .withEndAction { if (go) (if (dx > 0) right else left)?.invoke() }.start()
            }
        }
        return true
    }

    override fun onDraw(c: Canvas) {
        val dx = front.translationX
        if (abs(dx) < 1) return
        val h = height.toFloat()
        if (dx > 0) box.set(0f, 0f, (dx - 6 * dp).coerceAtLeast(0f), h) else box.set((width + dx + 6 * dp).coerceAtMost(width.toFloat()), 0f, width.toFloat(), h)
        paint.color = AeriaStyle.fade(if (dx > 0) AeriaStyle.GREEN else AeriaStyle.RED, if (armed) 1f else 0.7f)
        c.drawRoundRect(box, 16 * dp, 16 * dp, paint)
        if (box.width() < 34 * dp) return
        val icon = if (dx > 0) done else bin
        val s = (if (armed) 12 else 10) * dp
        val x = if (dx > 0) minOf(box.centerX(), 30 * dp) else maxOf(box.centerX(), width - 30 * dp)
        icon.setBounds((x - s).toInt(), (h / 2 - s).toInt(), (x + s).toInt(), (h / 2 + s).toInt())
        icon.draw(c)
    }

    companion object {
        /** Une ligne est sous le doigt : on ne redessine pas la liste. */
        var moving = false
    }
}

/** Trois points qui montent et descendent : Aeria réfléchit. */
class DotsView(c: Context) : View(c) {
    private val dp = resources.displayMetrics.density
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = c.getColor(R.color.aeria_fg2) }

    override fun onMeasure(w: Int, h: Int) = setMeasuredDimension((36 * dp).toInt(), (22 * dp).toInt())

    override fun onDraw(c: Canvas) {
        for (i in 0..2) {
            val p = AeriaStyle.phase(1100.0) - i * 0.16f
            val up = if (AeriaStyle.animated()) kotlin.math.sin((p * 2 * Math.PI)).toFloat().coerceAtLeast(0f) else 0f
            c.drawCircle((6 + i * 11) * dp, height / 2f + 2 * dp - 5 * dp * up, 3 * dp, paint)
        }
        if (AeriaStyle.animated() && isAttachedToWindow) postInvalidateOnAnimation()
    }
}

/**
 * Listes reconstruites sans à-coups : chaque élément porte une clé (`tag`). Après le changement, ceux qui restent
 * glissent de leur ancienne place à la nouvelle, et les nouveaux apparaissent.
 */
object Flow {
    private fun collect(v: View, top: Float, out: HashMap<String, Float>) {
        val y = top + v.top + v.translationY
        (v.tag as? String)?.let { out[it] = y }
        if (v is ViewGroup) for (i in 0 until v.childCount) collect(v.getChildAt(i), y, out)
    }

    fun change(root: ViewGroup, f: () -> Unit) {
        if (!AeriaStyle.animated() || !root.isLaidOut) { f(); return }
        val old = HashMap<String, Float>().also { collect(root, 0f, it) }
        f()
        root.viewTreeObserver.addOnPreDrawListener(object : android.view.ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (root.viewTreeObserver.isAlive) root.viewTreeObserver.removeOnPreDrawListener(this)
                move(root, 0f, 0f, old)
                return true
            }
        })
        root.invalidate()
    }

    /** `shift` : déplacement déjà porté par un parent. */
    private fun move(v: View, top: Float, shift: Float, old: Map<String, Float>) {
        val y = top + v.top
        var mine = shift
        val key = v.tag as? String
        if (key != null) {
            val was = old[key]
            if (was == null) {
                if (old.isNotEmpty()) enter(v, 0)
                return
            }
            val dy = was - y - shift
            if (abs(dy) > 1) {
                v.translationY = dy
                v.animate().translationY(0f).setDuration(300).setInterpolator(DecelerateInterpolator(2f)).start()
                mine += dy
            }
        }
        if (v is ViewGroup) for (i in 0 until v.childCount) move(v.getChildAt(i), y, mine, old)
    }

    /** Arrivée : léger glissement vers le haut et fondu. */
    fun enter(v: View, order: Int) {
        if (!AeriaStyle.animated()) return
        v.alpha = 0f
        v.translationY = 16 * v.resources.displayMetrics.density
        v.animate().alpha(1f).translationY(0f).setStartDelay(order * 35L).setDuration(280).setInterpolator(DecelerateInterpolator(2f)).start()
    }
}
