package dev.agentsoul.mobile

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import dev.agentsoul.mobile.ui.AppRoot
import dev.agentsoul.mobile.ui.theme.AgentSoulTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()   // 全面屏：内容画到系统栏下面，由 insets 让开（§6.4）
        super.onCreate(savedInstanceState)
        setContent {
            AgentSoulTheme {
                Surface(modifier = Modifier.fillMaxSize().safeDrawingPadding()) {
                    AppRoot()
                }
            }
        }
    }
}
