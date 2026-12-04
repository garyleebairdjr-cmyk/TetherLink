package link.tether.app

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/** The app's colours: the desktop's blue. */
@Composable fun TetherTheme(content: @Composable () -> Unit) = MaterialTheme(if (isSystemInDarkTheme()) DARK else LIGHT, content = content)

val LIGHT = lightColorScheme(
    primary = Color(0xFF3B50D6), onPrimary = Color.White, primaryContainer = Color(0xFFE0E5FF), onPrimaryContainer = Color(0xFF111B52),
    background = Color(0xFFF5F6FA), surface = Color.White, surfaceContainer = Color.White, surfaceVariant = Color(0xFFECEEF6),
)
val DARK = darkColorScheme(
    primary = Color(0xFF8FA0FF), onPrimary = Color(0xFF0D1230), primaryContainer = Color(0xFF2A3364), onPrimaryContainer = Color(0xFFE0E5FF),
    background = Color(0xFF12141C), surface = Color(0xFF191C27), surfaceContainer = Color(0xFF191C27), surfaceVariant = Color(0xFF262B3A),
)

/** Yellow, for what is not allowed or not on. */
@Composable fun warn() = if (isSystemInDarkTheme()) Color(0xFFFFBD73) else Color(0xFF95480B)

@Composable fun Panel(color: Color = MaterialTheme.colorScheme.surfaceContainer, inner: @Composable ColumnScope.() -> Unit) =
    Surface(Modifier.fillMaxWidth(), RoundedCornerShape(18.dp), color) {
        Column(Modifier.padding(18.dp), Arrangement.spacedBy(10.dp), content = inner)
    }

