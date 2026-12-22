package dev.agentsoul.mobile.ui.stage

/**
 * 内核情绪当灵境的「底色」（K-21，FFI 21 §1.21 B；和任务2 定的接法）：D16 导演照旧管 6 态、动作、轻语、冷却，
 * 情绪只把连续调制的目标值往上叠一点，舞台照旧平滑过渡。静谧（低功耗、动效关）时底色归零，和导演的静谧一致。
 * 系数是界面层的事，不进契约，设备上看观感再调：
 * - smile += 0.15 × max(0, valence)；
 * - blush += 0.10 × max(0, valence) × (1 - arousal)；
 * - 待机幅度 × (0.85 + 0.3 × arousal)；
 * - dominant = sleepy 时待机眼睛略眯。
 * iOS EmotionTint.swift、鸿蒙 EmotionTint.ets 是同一套。
 */
data class EmotionTint(
    /** -1..1 */
    val valence: Float,
    /** 0..1 */
    val arousal: Float,
    /** neutral / happy / tease / warm / think / curious / shock / shy / pout / sleepy */
    val dominant: String,
)

object EmotionBase {
    const val SMILE_K = 0.15f
    const val BLUSH_K = 0.10f

    /** 把底色叠到导演给的调制上；tint 为 null 原样返回。 */
    fun apply(m: AffectiveModulation, t: EmotionTint?): AffectiveModulation {
        if (t == null) return m
        val v = t.valence.coerceIn(-1f, 1f).coerceAtLeast(0f)
        val a = t.arousal.coerceIn(0f, 1f)
        return m.copy(
            smile = (m.smile + SMILE_K * v).coerceIn(0f, 1f),
            blush = (m.blush + BLUSH_K * v * (1f - a)).coerceIn(0f, 1f),
        )
    }

    /** 待机呼吸 / 摆动幅度的倍数；没有底色是 1。 */
    fun idleAmplitude(t: EmotionTint?): Float = if (t == null) 1f else 0.85f + 0.3f * t.arousal.coerceIn(0f, 1f)

    /** 待机时眼睛要不要略眯。 */
    fun sleepyEyes(t: EmotionTint?): Boolean = t?.dominant == "sleepy"
}
