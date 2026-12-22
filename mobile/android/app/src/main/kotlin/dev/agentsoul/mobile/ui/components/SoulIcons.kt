package dev.agentsoul.mobile.ui.components

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/**
 * 自绘线性图标（24 视口、2 宽描边），不引入图标库依赖。语义对应电脑端顶栏图标（main.rs:229-243）：
 * 对话 = Sparkles 气泡、灵境 = Galaxy 星芒、记忆 = 账册、事件 = 铃、设置 = 齿轮。
 */
object SoulIcons {
    private fun icon(name: String, vararg paths: String, fill: Boolean = false): ImageVector {
        val b = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
        paths.forEach { d ->
            b.addPath(
                pathData = addPathNodes(d),
                fill = if (fill) SolidColor(Color.Black) else null,
                stroke = if (fill) null else SolidColor(Color.Black),
                strokeLineWidth = 2f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
        }
        return b.build()
    }

    val Chat = icon("chat", "M5,5h14a1,1 0 0 1 1,1v9a1,1 0 0 1 -1,1H10l-5,4V6a1,1 0 0 1 1,-1z", "M9,10.5h6")
    val Stage = icon("stage", "M12,3l2.2,6.8L21,12l-6.8,2.2L12,21l-2.2,-6.8L3,12l6.8,-2.2z")
    val Memory = icon("memory", "M6,4h11a1,1 0 0 1 1,1v15H8a2,2 0 0 1 -2,-2z", "M6,18a2,2 0 0 1 2,-2h10", "M10,8h5")
    val Events = icon("events", "M6,16V11a6,6 0 0 1 12,0v5l1.5,2h-15z", "M10,21h4")
    val Settings = icon(
        "settings",
        "M12,8.5a3.5,3.5 0 1 0 0,7a3.5,3.5 0 1 0 0,-7z",
        "M12,2.5v2.5M12,19v2.5M2.5,12h2.5M19,12h2.5M5.3,5.3l1.8,1.8M16.9,16.9l1.8,1.8M5.3,18.7l1.8,-1.8M16.9,7.1l1.8,-1.8",
    )
    val Menu = icon("menu", "M4,7h16", "M4,12h16", "M4,17h16")
    val Back = icon("back", "M19,12H5", "M11,6l-6,6l6,6")
    val Down = icon("down", "M12,5v14", "M6,13l6,6l6,-6")
    val ChevronRight = icon("chevron_right", "M9,6l6,6l-6,6")
    val ChevronDown = icon("chevron_down", "M6,9l6,6l6,-6")
    val Plus = icon("plus", "M12,5v14", "M5,12h14")
    val Image = icon("image", "M4,5h16v14H4z", "M4,16l5,-5l4,4l3,-3l4,4", "M15.5,8.5h0.01")
    val Send = icon("send", "M4,12l16,-8l-6,16l-2.5,-6.5z")
    val Stop = icon("stop", "M7,7h10v10H7z", fill = true)
    val Inspector = icon("inspector", "M4,5h16v14H4z", "M14,5v14")
    val Search = icon("search", "M10.5,4a6.5,6.5 0 1 0 0,13a6.5,6.5 0 1 0 0,-13z", "M15.5,15.5L20,20")
    val Mic = icon("mic", "M12,3a3,3 0 0 1 3,3v6a3,3 0 0 1 -6,0V6a3,3 0 0 1 3,-3z", "M6,11a6,6 0 0 0 12,0", "M12,17v4", "M9,21h6")
}
