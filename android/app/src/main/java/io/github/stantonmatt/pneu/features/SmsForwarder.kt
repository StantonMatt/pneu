package io.github.stantonmatt.pneu.features

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony
import android.telephony.PhoneNumberUtils
import android.telephony.TelephonyManager
import android.os.SystemClock
import io.github.stantonmatt.pneu.*
import io.github.stantonmatt.pneu.data.*
import io.github.stantonmatt.pneu.protocol.*
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import java.time.LocalDateTime
import java.time.temporal.ChronoUnit
import java.util.Locale

/** Only RAM owns SMS. Monotonic expiry cannot be extended by a wall-clock change. */
internal class SmsQueue(private val elapsed:()->Long=SystemClock::elapsedRealtime) {
    class Entry(val id:String,val sender:String,val text:String,val receivedAt:Long,val expires:Long,
                val targets:MutableSet<DeliveryBinding>,val epoch:Long,val switches:Map<String,PairField>)
    private val entries=ArrayDeque<Entry>()
    private val trace=ArrayDeque<String>()
    /** Where a message was lost, for `dumpsys activity service`. Never a sender or text. */
    @Synchronized fun note(stage:String) {
        if(trace.size>=100)trace.removeFirst()
        trace.add("${LocalDateTime.now().truncatedTo(ChronoUnit.SECONDS)} $stage")
    }
    @Synchronized fun trace():List<String> = trace.toList()
    @Synchronized fun add(sender:String,text:String,receivedAt:Long,targets:Collection<DeliveryBinding>,epoch:Long=0,switches:Map<String,PairField> = emptyMap(),arrivedElapsed:Long=elapsed()) {
        expire()
        if(targets.isEmpty()) {note("SMS arrived; no computer to send it to");return}
        if(entries.size>=128)entries.removeFirst()
        val id=randomId()
        note("SMS ${id.take(8)} arrived for ${targets.size} computer(s)")
        entries.add(Entry(id,sender,text,receivedAt,arrivedElapsed+120_000,targets.toMutableSet(),epoch,switches))
    }
    @Synchronized fun remaining():Long? {expire();return entries.minOfOrNull {it.expires-elapsed()}}
    @Synchronized fun expire() {entries.removeAll {
        val expired=it.expires<=elapsed()
        if(expired && it.targets.isNotEmpty())note("SMS ${it.id.take(8)} expired; ${it.targets.size} computer(s) not reached")
        expired || it.targets.isEmpty()
    }}
    @Synchronized fun prune(p:Prefs,permission:Boolean) {
        entries.forEach {entry->if(entry.targets.removeAll {target-> !allowed(p,permission,target) || entry.epoch!=p.smsEpoch || entry.switches[target.pcId]?.let {it!=p.devices.find {it.deviceId==target.pcId}?.settings?.get("${p.deviceId}/${target.pcId}/sms")}==true})note("SMS ${entry.id.take(8)} withdrawn: SMS, Pause or pairing changed")}
        expire()
    }
    /** Snapshot emissions only wake cleanup; admission and pruning share current policy. */
    suspend fun pruneCurrent(policy:AdmissionPolicy,read:suspend ()->Prefs,permission:()->Boolean)=policy.locked {
        prune(read(),permission())
    }
    @Synchronized fun next(binding:DeliveryBinding):Entry? {expire();return entries.firstOrNull {binding in it.targets}}
    @Synchronized fun delivered(id:String,binding:DeliveryBinding) {
        entries.find {it.id==id}?.let {
            if(it.targets.remove(binding))note("SMS ${id.take(8)} answered by ${binding.pcId.take(8)} after ${elapsed()-it.expires+120_000} ms")
        }
        expire()
    }
    companion object {
        fun allowed(p:Prefs,permission:Boolean,target:DeliveryBinding):Boolean {
            val peer=p.devices.find {it.deviceId==target.pcId} ?: return false
            return p.sms && permission && !p.paused && !p.deliveryReset && target.phoneId==p.deviceId &&
                peer.pin==target.pin && peer.generation==target.generation && !peer.pairingLost &&
                peer.deviceId !in p.resetPeers && peer.smsSupported && peer.sendSms
        }
    }
}
class SmsForwarder(private val app:AppGraph) {
    internal val queue=SmsQueue()
    val changed=MutableStateFlow(0L)
    private val cleanup=Channel<Unit>(Channel.CONFLATED)
    init {
        app.scope.launch {
            app.prefs.collect {pruneCurrent()}
        }
        app.scope.launch {while(isActive) {
            pruneCurrent()
            val remaining=queue.remaining()
            if(remaining==null)cleanup.receive() else withTimeoutOrNull(remaining.coerceAtLeast(1)) {cleanup.receive()}
        }}
    }
    private suspend fun pruneCurrent()=queue.pruneCurrent(app.preferences.policy,app.preferences::read) {
        app.context.granted(Manifest.permission.RECEIVE_SMS)
    }
    suspend fun received(sender:String,text:String,receivedAt:Long,arrivedElapsed:Long=SystemClock.elapsedRealtime()) {
        if(sender.isEmpty() || sender.toByteArray().size>256 || text.toByteArray().size>16384 || '\u0000' in sender || '\u0000' in text)return
        app.preferences.policy.locked {
            val p=app.preferences.read()
            val targets=p.devices.map {DeliveryBinding(p.deviceId,it.pin,it.deviceId,it.generation)}
                .filter {SmsQueue.allowed(p,app.context.granted(Manifest.permission.RECEIVE_SMS),it)}
            queue.add(sender,text,receivedAt,targets,p.smsEpoch,p.devices.mapNotNull {peer->peer.settings["${p.deviceId}/${peer.deviceId}/sms"]?.let {peer.deviceId to it}}.toMap(),arrivedElapsed)
        }
        changed.update {it+1};cleanup.trySend(Unit)
        app.connection.kick()
    }
}
/** RECEIVE_SMS is signature-protected; no SMS provider/READ_SMS/contacts access. */
class SmsReceiver:BroadcastReceiver() {
    override fun onReceive(context:Context,intent:Intent) {
        if(intent.action!=Telephony.Sms.Intents.SMS_RECEIVED_ACTION)return
        val receivedAt=System.currentTimeMillis()
        val arrivedElapsed=SystemClock.elapsedRealtime()
        val messages=Telephony.Sms.Intents.getMessagesFromIntent(intent)
        val pending=goAsync()
        context.graph.scope.launch {
            try {
                withTimeout(9000) {
                    val app=context.graph
                    app.awaitPrefs()
                    if(!app.prefs.value.sms || app.prefs.value.paused || !context.granted(Manifest.permission.RECEIVE_SMS)) {
                        app.sms.queue.note("SMS arrived; not sent: SMS off, paused or no permission")
                        return@withTimeout
                    }
                    // Android 17 can hold codes for hours before apps get them.
                    val held=(receivedAt-(messages.maxOfOrNull {it.timestampMillis} ?: receivedAt))/1000
                    if(held>60)app.sms.queue.note("Next SMS reached Pneu $held s after the network sent it")
                    val country=context.getSystemService(TelephonyManager::class.java).simCountryIso.uppercase(Locale.ROOT)
                    messages.groupBy {it.originatingAddress.orEmpty()}.forEach {(address,parts)->
                        val sender=if(address.any(Char::isLetter) || address.count(Char::isDigit)<=6)address
                            else PhoneNumberUtils.formatNumber(address,country) ?: address
                        app.sms.received(sender,parts.joinToString("") {it.messageBody.orEmpty()},receivedAt,arrivedElapsed)
                    }
                    // SMS broadcasts are an Android background-start exemption.
                    PneuService.start(context)
                }
            } catch(_:Exception) {
                // Never put sender, text, or exceptions containing PDUs in logs.
                runCatching {context.graph.sms.queue.note("SMS arrived; handling it failed")}
            }
            finally {pending.finish()}
        }
    }
}

/** A connection kept alive only for SMS must not invite ordinary incoming data. */
internal object SmsReceiveCapabilities {
    fun smsOnly(mobile:Boolean,mobileAllowed:Boolean)=mobile && !mobileAllowed
    fun forRoute(mobile:Boolean,mobileAllowed:Boolean,allowRinging:Boolean=true):List<String> =
        if(smsOnly(mobile,mobileAllowed))listOf("mesh",CAP_SMS,"setup") + if(allowRinging)listOf(CAP_RING) else emptyList()
        else phoneComputerCapabilities(allowRinging) + CAP_SMS
}
