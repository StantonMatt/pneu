package io.github.stantonmatt.pneu

import android.Manifest
import android.companion.CompanionDeviceManager
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.compose.runtime.*
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import io.github.stantonmatt.pneu.data.*
import io.github.stantonmatt.pneu.features.*
import org.junit.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import java.io.File
import java.util.regex.Pattern

/** Full app UI, real SMS permission and system CDM chooser; link success is a shell fixture. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class SmsCompanionDeviceTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val app = context.graph
    private val manager = context.getSystemService(CompanionDeviceManager::class.java)
    private val device = UiDevice.getInstance(instrumentation)
    private val computer = Peer("joaquin-pc", "a".repeat(64), "b".repeat(32), emptyList(), generation=1,smsSupported=true)
    private var requested by mutableStateOf<String?>("settings")
    private var refresh by mutableIntStateOf(0)
    // JUnit runs @After even when the assumption skips; never reset a real device.
    private var prepared = false

    @Before fun prepare() = runBlocking<Unit> {
        assumeTrue("Isolated API 37 emulator only", Build.VERSION.SDK_INT >= 37 && Build.HARDWARE in listOf("ranchu", "goldfish"))
        prepared = true
        DeviceFixture.reset()
        context.getSharedPreferences("permission_attempts",android.content.Context.MODE_PRIVATE).edit().clear().commit()
        manager.myAssociations.forEach {manager.disassociate(it.id)}
        app.preferences.store.edit {
            PeerRegistry.write(it, listOf(computer))
            it[booleanPreferencesKey("setup")]=true
        }
        app.prefs.first {it.setup && it.devices.size==1}
        for(permission in listOf(Manifest.permission.ACCESS_LOCAL_NETWORK,Manifest.permission.POST_NOTIFICATIONS,
            Manifest.permission.READ_MEDIA_IMAGES,Manifest.permission.READ_MEDIA_VIDEO))
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName,permission)
        device.executeShellCommand("cmd deviceidle whitelist +${context.packageName}")
        device.executeShellCommand("svc bluetooth enable")
        device.executeShellCommand("settings put secure location_mode 3")
    }
    @After fun cleanup() = runBlocking<Unit> {
        if (!prepared) return@runBlocking
        manager.myAssociations.forEach {manager.disassociate(it.id)}
        DeviceFixture.reset()
    }
    private fun show() { compose.setContent {PneuScreen(requested,refresh,{requested=null})} }
    private fun go(screen:String) {compose.runOnIdle {requested=screen;refresh++};compose.waitForIdle()}
    private fun capture(name:String) {
        compose.waitForIdle()
        Thread.sleep(400) // Wait for the native window to present the Compose frame.
        device.waitForIdle()
        val output=File(context.getExternalFilesDir(null),"otp-cdm/screens").apply {mkdirs()}
        assertTrue(device.takeScreenshot(File(output,"$name.png")))
        device.dumpWindowHierarchy(File(output,"$name.xml"))
    }
    private fun syntheticLink() {
        val output=device.executeShellCommand("cmd companiondevice associate 0 ${context.packageName} 02:00:00:00:48:29")
        assertFalse(output,output.contains("Exception"))
        assertEquals(1,manager.myAssociations.size)
        assertNull(manager.myAssociations.single().deviceProfile)
        assertFalse(manager.myAssociations.single().isSelfManaged)
        compose.runOnIdle {refresh++}
        compose.waitForIdle()
    }

    @Test fun a_newSmsGrantChainsDisclosurePermissionAndSystemLink() {
        assertFalse("Host must revoke RECEIVE_SMS before this class",context.granted(Manifest.permission.RECEIVE_SMS))
        show()
        compose.onNodeWithText("SMS messages").performClick()
        compose.onNodeWithText(context.getString(R.string.sms_disclosure_text_17)).assertIsDisplayed()
        capture("17-sms-disclosure")
        compose.onNodeWithText("Continue").performClick()
        val allowSelector=By.res(Pattern.compile(".*:id/permission_allow_button"))
        assertTrue(device.wait(Until.hasObject(allowSelector),10000))
        capture("17-sms-permission")
        // A denied SMS grant must leave SMS off and must never start the link step.
        val deny=device.findObject(By.res(Pattern.compile(".*:id/permission_deny_button")))
        assertNotNull(deny)
        deny.click()
        compose.waitForIdle()
        assertFalse(app.prefs.value.sms)
        assertFalse(device.hasObject(By.pkg("com.android.companiondevicemanager")))
        compose.onNodeWithText("SMS messages").performClick()
        compose.onNodeWithText("Continue").performClick()
        val allow=device.wait(Until.findObject(allowSelector),5000)
        assertNotNull("SMS permission Allow button",allow)
        allow.click()
        compose.waitUntil(10000) {device.hasObject(By.pkg("com.android.companiondevicemanager"))}
        capture("17-system-link-dialog")
        device.pressBack()
        assertTrue(device.wait(Until.gone(By.pkg("com.android.companiondevicemanager")),5000))
        compose.waitUntil(5000) {app.prefs.value.sms}
        compose.onNodeWithText("Can't get codes").assertIsDisplayed()
        go("home")
        compose.onNodeWithText("Pneu can't get SMS codes").assertIsDisplayed()
        capture("17-home-unlinked")
        go("permissions")
        compose.onNodeWithText("SMS codes").assertIsDisplayed()
        compose.onNodeWithText("Link").assertIsEnabled()
        capture("17-permissions-unlinked")
        compose.onNodeWithText("Link").performClick()
        compose.waitUntil(10000) {device.hasObject(By.pkg("com.android.companiondevicemanager"))}
        device.pressBack()
        assertTrue(device.wait(Until.gone(By.pkg("com.android.companiondevicemanager")),5000))
        compose.onNodeWithText(context.getString(R.string.sms_companion_not_found)).assertDoesNotExist()
        compose.onNodeWithText("Link").assertIsEnabled()
        syntheticLink()
        compose.onNodeWithText("SMS codes").assertIsDisplayed()
        compose.onNodeWithText("Link").assertDoesNotExist()
        capture("17-permissions-linked")
        go("home")
        compose.onNodeWithText("Pneu can't get SMS codes").assertDoesNotExist()
        capture("17-home-linked")
        go("settings")
        compose.onNodeWithText("Can't get codes").assertDoesNotExist()
        capture("17-settings-linked")
        manager.myAssociations.forEach {manager.disassociate(it.id)}
        compose.runOnIdle {refresh++}
        compose.onNodeWithText("Can't get codes").assertIsDisplayed()
    }

    @Test fun b_existingGrantSkipsDisclosureAndLinkWhileToggleKeepsAssociation() = runBlocking<Unit> {
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName,Manifest.permission.RECEIVE_SMS)
        show()
        compose.onNodeWithText("SMS messages").performClick()
        compose.waitUntil(5000) {app.prefs.value.sms}
        compose.onNodeWithText(context.getString(R.string.sms_disclosure_title)).assertDoesNotExist()
        assertFalse(device.hasObject(By.pkg("com.android.companiondevicemanager")))
        // The unlinked detail reopens the system link without turning SMS off.
        capture("17-settings-unlinked")
        compose.onNodeWithText("Can't get codes").performClick()
        compose.waitUntil(10000) {device.hasObject(By.pkg("com.android.companiondevicemanager"))}
        capture("17-settings-detail-link")
        device.pressBack()
        assertTrue(device.wait(Until.gone(By.pkg("com.android.companiondevicemanager")),5000))
        assertTrue(app.prefs.value.sms)
        compose.onNodeWithText("Can't get codes").assertIsDisplayed()
        syntheticLink()
        compose.onNodeWithText("SMS messages").performClick()
        compose.waitUntil(5000) {!app.prefs.value.sms}
        assertEquals(1,manager.myAssociations.size)
        go("permissions")
        compose.onNodeWithText("SMS codes").assertDoesNotExist()
        go("home")
        compose.onNodeWithText("Pneu can't get SMS codes").assertDoesNotExist()
        app.preferences.store.edit {PeerRegistry.write(it,listOf(computer,computer.copy(deviceId="c".repeat(32),pin="c".repeat(64))))}
        app.prefs.first {it.devices.size==2}
        assertTrue(app.forgetBinding(confirmed=ConfirmedBinding.from(app.preferences.read(),computer.deviceId)))
        assertEquals(1,manager.myAssociations.size)
        val remaining=app.preferences.read()
        assertTrue(app.forgetBinding(confirmed=ConfirmedBinding.from(remaining,remaining.devices.single().deviceId)))
        assertTrue(manager.myAssociations.isEmpty())
    }

    @Test fun c_timeoutHasRetryDetailUntilLeavingPermissions() = runBlocking<Unit> {
        app.preferences.toggle("sms",true)
        app.prefs.first {it.sms}
        requested="permissions"
        show()
        val model=androidx.lifecycle.ViewModelProvider(compose.activity)[SmsCompanionModel::class.java]
        compose.runOnIdle {model.finishFailure(true)}
        compose.onNodeWithText(context.getString(R.string.sms_companion_not_found)).assertIsDisplayed()
        capture("17-permissions-not-found")
        go("home");go("permissions")
        compose.onNodeWithText(context.getString(R.string.sms_companion_not_found)).assertDoesNotExist()
        compose.onNodeWithText("Link").assertIsEnabled()
    }

    @Test fun d_linkCheckWaitsForAPairingThatIsFinishing() = runBlocking<Unit> {
        app.preferences.store.edit {PeerRegistry.write(it,emptyList())}
        app.prefs.first {it.devices.isEmpty()}
        val output=device.executeShellCommand("cmd companiondevice associate 0 ${context.packageName} 02:00:00:00:48:29")
        assertFalse(output,output.contains("Exception"))
        assertEquals(1,manager.myAssociations.size)
        val locked=CompletableDeferred<Unit>()
        val finish=CompletableDeferred<Unit>()
        // A pairing holds the binding lock and commits its computer only when told to.
        val pairing=launch(Dispatchers.IO) {app.withBindingLifecycle {
            locked.complete(Unit)
            finish.await()
            app.preferences.store.edit {PeerRegistry.write(it,listOf(computer))}
        }}
        locked.await()
        val check=launch(Dispatchers.IO) {app.recheckSmsLink()}
        // Unlocked, the check would read no computers and remove the link right away.
        assertNull(withTimeoutOrNull(1000) {check.join()})
        assertEquals(1,manager.myAssociations.size)
        finish.complete(Unit)
        pairing.join();check.join()
        assertEquals(1,manager.myAssociations.size)
    }
}
