package io.github.stantonmatt.pneu

import android.os.Build
import androidx.activity.ComponentActivity
import androidx.compose.runtime.*
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.UiDevice
import io.github.stantonmatt.pneu.connection.LinkState
import io.github.stantonmatt.pneu.data.*
import io.github.stantonmatt.pneu.features.*
import io.github.stantonmatt.pneu.ui.*
import kotlinx.coroutines.runBlocking
import org.junit.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.runner.RunWith
import java.io.File

/** Presentation-only SMS-on fixture: never resets or edits this emulator's preferences. */
@RunWith(AndroidJUnit4::class)
class SmsCompanionLegacyDeviceTest {
    @get:Rule val compose=createAndroidComposeRule<ComponentActivity>()
    @Test fun noCodeLinkUiBeforeAndroid17() = runBlocking<Unit> {
        assumeTrue(Build.VERSION.SDK_INT<37 && Build.HARDWARE in listOf("ranchu","goldfish"))
        val instrumentation=InstrumentationRegistry.getInstrumentation()
        val context=instrumentation.targetContext
        context.graph.initialized.await()
        val saved=context.graph.preferences.read()
        val p=saved.copy(sms=true,peer=Peer("Computer","a".repeat(64),"b".repeat(32),emptyList()))
        val health=context.health(p)
        assertTrue(health.smsCodes)
        assertFalse(SmsCompanionLinks.visible(p))
        var screen by mutableStateOf("settings")
        compose.setContent {CompositionLocalProvider(LocalUiActions provides UiActions {message,_->fail(message)}) {PneuTheme {
            Surface(Modifier.fillMaxSize(),color=LocalPneuColors.current.bg) {
                when(screen) {
                    "settings"->SettingsScreen(p,health,0,{},{})
                    "permissions"->SetupScreen(false,health,0,{},{},{})
                    else->HomeScreen(p,LinkState(),emptyList(),health,Modifier,{},{},{})
                }
            }
        }}}
        val output=File(context.getExternalFilesDir(null),"otp-cdm/screens").apply {mkdirs()}
        for(page in listOf("settings","permissions","home")) {
            compose.runOnIdle {screen=page}
            compose.onNodeWithText("SMS codes").assertDoesNotExist()
            compose.onNodeWithText("Can't get codes").assertDoesNotExist()
            compose.onNodeWithText("Pneu can't get SMS codes").assertDoesNotExist()
            compose.onNodeWithText("Link").assertDoesNotExist()
            compose.waitForIdle()
            Thread.sleep(400) // Wait for the native surface to present the selected screen.
            assertTrue(UiDevice.getInstance(instrumentation).takeScreenshot(File(output,"15-$page.png")))
        }
        assertEquals(saved,context.graph.preferences.read())
    }
}
