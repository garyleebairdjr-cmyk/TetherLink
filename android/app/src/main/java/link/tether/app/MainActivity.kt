package link.tether.app

import android.Manifest
import android.app.AppOpsManager
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import android.annotation.SuppressLint
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.delay
import link.tether.protocol.*
import java.util.concurrent.CompletableFuture
import kotlin.concurrent.thread

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Demo.start(this)
        // Video demo scenes of a call open the call screen, which is not reachable from outside the app;
        // video-contacts and video-quality are the Video tab.
        Demo.scene?.takeIf { it.startsWith("video-") && it != "video-contacts" && it != "video-quality" }?.let { v ->
            startActivity(android.content.Intent(this, VideoCallActivity::class.java).putExtra("demo", v)); finish(); return
        }
        setContent {
            TetherTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { Home(this) }
            }
        }
    }
    override fun onResume() {
        super.onResume()
        if (Demo.on) return
        Bt.bounced(this)
        LinkService.messages(this).forgetNames()
        try { LinkService.start(this) } catch (_: Exception) {}
    }
}

