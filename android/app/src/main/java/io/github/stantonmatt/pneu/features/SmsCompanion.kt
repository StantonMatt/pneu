package io.github.stantonmatt.pneu.features

import android.annotation.SuppressLint
import android.app.Application
import android.companion.AssociationInfo
import android.companion.AssociationRequest
import android.companion.BluetoothDeviceFilter
import android.companion.CompanionDeviceManager
import android.content.Context
import android.content.IntentSender
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.launch
import io.github.stantonmatt.pneu.data.Peer
import io.github.stantonmatt.pneu.data.Prefs
import io.github.stantonmatt.pneu.graph

/** Link trust belongs to the app; forwarding still follows each Pneu pair's SMS switch. */
internal object SmsCompanionLinks {
    fun visible(p: Prefs, sdk: Int = Build.VERSION.SDK_INT) = sdk >= 37 && p.sms && p.devices.isNotEmpty()
    fun linked(context: Context): Boolean = Build.VERSION.SDK_INT >= 37 && runCatching {
        context.getSystemService(CompanionDeviceManager::class.java)?.myAssociations?.isNotEmpty() == true
    }.getOrDefault(false)
    fun removeIfUnpaired(context: Context, p: Prefs) {
        if (Build.VERSION.SDK_INT < 37 || p.devices.isNotEmpty()) return
        // The Bluetooth identity does not select SMS recipients. Keep app trust until
        // the last Pneu computer is unpaired; never remove a Bluetooth bond.
        context.getSystemService(CompanionDeviceManager::class.java)?.let { manager ->
            manager.myAssociations.forEach { manager.disassociate(it.id) }
        }
    }
}

/** Keep the request and callbacks across rotation; no app flag substitutes for CDM status. */
internal class SmsCompanionModel(application: Application) : AndroidViewModel(application) {
    private val manager = application.getSystemService(CompanionDeviceManager::class.java)
    val supported = application.packageManager.hasSystemFeature(PackageManager.FEATURE_COMPANION_DEVICE_SETUP) &&
        application.packageManager.hasSystemFeature(PackageManager.FEATURE_BLUETOOTH) && manager != null
    var associated by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    var failed by mutableStateOf(false)
        private set
    var fromSettings by mutableStateOf(false)
        private set
    var pending by mutableStateOf<IntentSender?>(null)
        private set
    private var attempt = 0

    fun refresh() {
        associated = supported && runCatching { manager!!.myAssociations.isNotEmpty() }.getOrDefault(false)
        if (associated) failed = false
    }

    // Null profile, system-managed, classic Bluetooth: no REQUEST_COMPANION_* permission.
    @SuppressLint("MissingPermission")
    fun associate(peers: List<Peer>, settings: Boolean = false) {
        if (busy || peers.isEmpty()) return
        refresh()
        if (associated) return
        clearFailure()
        fromSettings = settings
        if (!supported) { failed = true; return }
        val current = ++attempt
        busy = true
        try {
            val request = AssociationRequest.Builder()
                .addDeviceFilter(BluetoothDeviceFilter.Builder().build())
                .build()
            manager!!.associate(request, getApplication<Application>().mainExecutor,
                object : CompanionDeviceManager.Callback() {
                    override fun onAssociationPending(intentSender: IntentSender) {
                        if (current == attempt) pending = intentSender
                    }
                    override fun onAssociationCreated(associationInfo: AssociationInfo) {
                        if (current != attempt) return
                        viewModelScope.launch {
                            // Recheck durable pairs if the last unpair raced the system dialog. The
                            // binding lock keeps a pairing that finishes now from being read stale.
                            val context = getApplication<Application>()
                            val graph = context.graph
                            graph.withBindingLifecycle {
                                PostCommit.maintainSuspending { SmsCompanionLinks.removeIfUnpaired(context, graph.preferences.read()) }
                            }
                            pending = null; busy = false; failed = false; refresh()
                        }
                    }
                    override fun onFailure(error: CharSequence?) {
                        if (current == attempt) finishFailure(error?.toString() !in listOf("canceled", "user_rejected"))
                    }
                    override fun onFailure(errorCode: Int, error: CharSequence?) {
                        if (current == attempt) finishFailure(errorCode != CompanionDeviceManager.RESULT_CANCELED && errorCode != CompanionDeviceManager.RESULT_USER_REJECTED)
                    }
                })
        } catch (_: Exception) { finishFailure(true) }
    }

    fun takePending(): IntentSender? = pending.also { pending = null }
    fun chooserFinished(resultCode: Int) {
        busy = false
        if (resultCode == CompanionDeviceManager.RESULT_DISCOVERY_TIMEOUT) failed = true
        refresh()
    }
    fun finishFailure(showMessage: Boolean) { pending = null; busy = false; failed = showMessage; refresh() }
    fun clearFailure() { failed = false }
}

internal val LocalSmsCompanion = staticCompositionLocalOf<SmsCompanionModel?> { null }

/** One launcher at app level, so the permission -> link chain survives screen changes. */
@Composable internal fun rememberSmsCompanion(refresh: Int): SmsCompanionModel {
    val activity = LocalActivity.current as ComponentActivity
    val model = remember(activity) { ViewModelProvider(activity)[SmsCompanionModel::class.java] }
    val chooser = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) {
        model.chooserFinished(it.resultCode)
    }
    LaunchedEffect(refresh) { if (Build.VERSION.SDK_INT >= 37) model.refresh() }
    LaunchedEffect(model.pending) {
        model.takePending()?.let {
            try { chooser.launch(IntentSenderRequest.Builder(it).build()) }
            catch (_: Exception) { model.finishFailure(true) }
        }
    }
    return model
}
