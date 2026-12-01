package io.github.stantonmatt.pneu

import io.github.stantonmatt.pneu.features.PermissionPolicy
import io.github.stantonmatt.pneu.features.notificationAccess
import io.github.stantonmatt.pneu.features.SmsCompanionLinks
import android.Manifest
import android.app.*
import android.app.usage.UsageStatsManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/** These checks also run after returning from OEM settings. Samsung does not expose its sleeping list. */
data class Health(val photos: Boolean, val notifications: Boolean, val battery: Boolean, val sleeping: Boolean, val killed: Boolean = false, val channelBlocked:Boolean=false,val backgroundRestricted:Boolean=false,val localNetwork:Boolean=true,val notificationMirroring:Boolean=true,val sms:Boolean=true,val smsCodes:Boolean=true) {
    val issues: List<Int> get() = buildList {
        if(!notificationMirroring)add(R.string.notification_access_off)
        if(!localNetwork) add(R.string.banner_local_network)
        if(!photos) add(R.string.banner_photos)
        if(!sms) add(R.string.banner_sms)
        if(!smsCodes) add(R.string.banner_sms_codes)
        if(killed) add(R.string.banner_killed)
        if(!battery) add(R.string.banner_battery)
        if(!sleeping) add(R.string.banner_never_sleeping)
        if(!notifications) add(R.string.banner_notifications)
    }
}
fun Context.granted(permission: String) = ContextCompat.checkSelfPermission(this,permission) == PackageManager.PERMISSION_GRANTED
fun Context.health(p:io.github.stantonmatt.pneu.data.Prefs=graph.prefs.value): Health {
    check(p.loaded) {"Settings not loaded"}
    val photos=granted(Manifest.permission.READ_MEDIA_IMAGES) && (!p.recordings || granted(Manifest.permission.READ_MEDIA_VIDEO))
    val nm=getSystemService(NotificationManager::class.java)
    val channelBlocked=nm.getNotificationChannel(StatusNotificationChannel.id(this))?.importance==NotificationManager.IMPORTANCE_NONE
    val notifications=NotificationManagerCompat.from(this).areNotificationsEnabled() && !channelBlocked
    val am=getSystemService(ActivityManager::class.java)
    val batteryExempt=getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)
    val battery=batteryExempt && !am.isBackgroundRestricted
    val bucket=getSystemService(UsageStatsManager::class.java).appStandbyBucket
    val killed=p.peer!=null && ServiceEvidence.killed(this)
    if(killed && p.neverSleeping)graph.invalidateSleeping()
    val sleeping=!Build.MANUFACTURER.equals("samsung",true) || PermissionPolicy.sleeping(p.neverSleeping,bucket<UsageStatsManager.STANDBY_BUCKET_RARE,killed,batteryExempt)
    return Health(photos,notifications,battery,sleeping,killed,channelBlocked,am.isBackgroundRestricted,Build.VERSION.SDK_INT<37 || granted(Manifest.permission.ACCESS_LOCAL_NETWORK),!p.notificationConsent.enabled || notificationAccess(),!p.sms || granted(Manifest.permission.RECEIVE_SMS),!SmsCompanionLinks.visible(p) || SmsCompanionLinks.linked(this))
}
