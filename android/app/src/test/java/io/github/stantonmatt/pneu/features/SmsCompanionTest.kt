package io.github.stantonmatt.pneu.features

import android.app.Application
import io.github.stantonmatt.pneu.data.Peer
import io.github.stantonmatt.pneu.data.Prefs
import io.github.stantonmatt.pneu.Health
import io.github.stantonmatt.pneu.R
import android.companion.DeviceFilter
import org.robolectric.util.ReflectionHelpers
import android.companion.BluetoothDeviceFilter
import android.companion.CompanionDeviceManager
import android.content.pm.PackageManager
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, manifest = Config.NONE)
class SmsCompanionTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(CompanionDeviceManager::class.java)
    private val cdm = shadowOf(manager)

    private val peers = listOf(Peer("Computer", "a".repeat(64), "b".repeat(32), emptyList()))

    @Before fun enableFeatures() {
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_COMPANION_DEVICE_SETUP, true)
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_BLUETOOTH, true)
    }

    @Test fun requestUsesSystemBluetoothChooserWithoutProfileOrSelfManagement() {
        val model = SmsCompanionModel(app)
        model.associate(peers)
        val request = cdm.lastAssociationRequest
        assertNotNull(request)
        assertNull(request.deviceProfile)
        assertFalse(request.isSelfManaged)
        assertFalse(request.isSingleDevice)
        val filters = ReflectionHelpers.callInstanceMethod<List<DeviceFilter<*>>>(request, "getDeviceFilters")
        assertEquals(1, filters.size)
        assertTrue(filters.single() is BluetoothDeviceFilter)
        assertTrue(model.busy)
        cdm.lastAssociationCallback.onFailure("Discovery failed")
        assertFalse(model.busy)
        assertTrue(model.failed)
        model.associate(peers)
        assertTrue(model.busy)
        assertFalse(model.failed)
        model.chooserFinished(CompanionDeviceManager.RESULT_CANCELED)
        assertFalse(model.busy)
    }

    @Test fun stateComesFromCdmAndRemovalDoesNotLeaveAnAppFlag() {
        val model = SmsCompanionModel(app)
        model.refresh()
        assertFalse(model.associated)
        cdm.addAssociation("00:11:22:33:44:55")
        model.refresh()
        assertTrue(model.associated)
        assertTrue(SmsCompanionModel(app).also { it.refresh() }.associated)
        manager.myAssociations.forEach { manager.disassociate(it.id) }
        model.refresh()
        assertFalse(model.associated)
        assertTrue(manager.myAssociations.isEmpty())
    }

    @Test fun cancellingIsSilentAndTimeoutCanBeRetried() {
        val model = SmsCompanionModel(app)
        model.associate(peers)
        cdm.lastAssociationCallback.onFailure("user_rejected")
        assertFalse(model.failed)
        assertFalse(model.busy)
        model.associate(peers)
        cdm.lastAssociationCallback.onFailure("discovery_timeout")
        assertTrue(model.failed)
        assertFalse(model.busy)
        model.clearFailure()
        assertFalse(model.failed)
    }

    @Test fun codesOnlyAppearOn17WithSmsAndAPairedComputer() {
        val p = Prefs(sms=true, peers=peers)
        assertFalse(SmsCompanionLinks.visible(p, 36))
        assertTrue(SmsCompanionLinks.visible(p, 37))
        assertFalse(SmsCompanionLinks.visible(p.copy(sms=false), 37))
        assertFalse(SmsCompanionLinks.visible(p.copy(peers=emptyList()), 37))
        val health = Health(true,true,true,true,smsCodes=false)
        assertEquals(listOf(R.string.banner_sms_codes), health.issues)
        assertEquals(listOf(R.string.banner_sms,R.string.banner_sms_codes), health.copy(sms=false).issues)
    }

    @Test fun unsupportedDevicesDoNotStartDiscovery() {
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_COMPANION_DEVICE_SETUP, false)
        val model = SmsCompanionModel(app)
        assertFalse(model.supported)
        model.associate(peers)
        assertFalse(model.busy)
        assertNull(cdm.lastAssociationRequest)
    }
}
