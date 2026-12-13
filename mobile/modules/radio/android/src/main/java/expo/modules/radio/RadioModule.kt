package expo.modules.radio

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.telephony.CellSignalStrengthLte
import android.telephony.CellSignalStrengthNr
import android.telephony.ServiceState
import android.telephony.SignalStrength
import android.telephony.SubscriptionManager
import android.telephony.TelephonyCallback
import android.telephony.TelephonyManager
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

class RadioModule : Module() {
  // Process-local salt keeps the route comparison opaque and unlinkable across launches.
  private val routeSalt = UUID.randomUUID()
  private val routeVersion = AtomicLong()
  private val observedNetwork = AtomicReference<Network?>()
  private var watcher: ConnectivityManager? = null
  private var receiverContext: Context? = null
  private val networkCallback = object : ConnectivityManager.NetworkCallback() {
    override fun onAvailable(network: Network) {
      if (observedNetwork.getAndSet(network) != network) routeVersion.incrementAndGet()
    }

    override fun onLost(network: Network) {
      val observed = observedNetwork.get()
      if (observed == network && observedNetwork.compareAndSet(observed, null)) {
        routeVersion.incrementAndGet()
      }
    }
  }
  private val airplaneReceiver = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) { routeVersion.incrementAndGet() }
  }

  override fun definition() = ModuleDefinition {
    Name("SagappsRadio")
    Function("requestId") { UUID.randomUUID().toString() }
    AsyncFunction("installationPublicKey") { InstallationKey.publicKey() }
    AsyncFunction("signCanonical") { payload: String -> InstallationKey.sign(payload) }
    AsyncFunction("powerAllowed") {
      val context = appContext.reactContext
      val battery = context?.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
      val saver = context?.getSystemService(PowerManager::class.java)?.isPowerSaveMode
      battery != null && saver != null && canMeasure(
        battery.getIntExtra(BatteryManager.EXTRA_LEVEL, -1),
        battery.getIntExtra(BatteryManager.EXTRA_SCALE, -1),
        battery.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) > 0,
        saver
      )
    }
    AsyncFunction("collectionNoticeActive") { taskName: String ->
      val context = appContext.reactContext
      val manager = context?.getSystemService(NotificationManager::class.java)
      context != null && manager != null && manager.areNotificationsEnabled() && manager.activeNotifications.any { notice ->
        val notification = notice.notification
        val channel = notification.channelId
        // Expo Location scopes the foreground service channel to app scope and task name.
        notice.packageName == context.packageName && channel?.endsWith(":$taskName") == true &&
          (notification.flags and Notification.FLAG_FOREGROUND_SERVICE) != 0 &&
          (manager.getNotificationChannel(channel)?.importance ?: 0) > NotificationManager.IMPORTANCE_NONE
      }
    }
    AsyncFunction("diagnose") { includeSignal: Boolean ->
      val context = appContext.reactContext
      val granted = context?.checkSelfPermission(Manifest.permission.READ_PHONE_STATE) ==
        PackageManager.PERMISSION_GRANTED
      guarded(granted) { diagnose(checkNotNull(context), includeSignal) }
    }
    OnDestroy {
      releaseRouteWatcher()
    }
  }

  @Synchronized
  private fun watchRoute(context: Context, manager: ConnectivityManager) {
    if (watcher == null) {
      observedNetwork.set(manager.activeNetwork)
      manager.registerDefaultNetworkCallback(networkCallback)
      watcher = manager
    }
    if (receiverContext == null) {
      val application = context.applicationContext
      val intent = IntentFilter(Intent.ACTION_AIRPLANE_MODE_CHANGED)
      if (Build.VERSION.SDK_INT >= 33) {
        application.registerReceiver(airplaneReceiver, intent, Context.RECEIVER_NOT_EXPORTED)
      } else {
        application.registerReceiver(airplaneReceiver, intent)
      }
      receiverContext = application
    }
  }

  @Synchronized
  private fun releaseRouteWatcher() {
    watcher?.unregisterNetworkCallback(networkCallback)
    receiverContext?.unregisterReceiver(airplaneReceiver)
    watcher = null
    receiverContext = null
  }

  private class SignalCallback : TelephonyCallback(), TelephonyCallback.SignalStrengthsListener {
    val received = CountDownLatch(1)
    @Volatile var strength: SignalStrength? = null

    override fun onSignalStrengthsChanged(signalStrength: SignalStrength) {
      strength = signalStrength
      received.countDown()
    }
  }

  @SuppressLint("MissingPermission")
  private fun signal(context: Context, phone: TelephonyManager): SignalStrength? {
    val listener = SignalCallback()
    phone.registerTelephonyCallback(context.mainExecutor, listener)
    try {
      listener.received.await(100, TimeUnit.MILLISECONDS)
      return listener.strength ?: phone.signalStrength
    } finally {
      phone.unregisterTelephonyCallback(listener)
    }
  }

  @SuppressLint("MissingPermission") // guarded before entry; permission changes fail closed
  private fun diagnose(context: Context, includeSignal: Boolean): Diagnostic {
    val unavailable = mapOf("state" to "unavailable")
    val airplane = Settings.Global.getInt(context.contentResolver, Settings.Global.AIRPLANE_MODE_ON, -1)
    if (airplane == 1) return mapOf("state" to "airplane_mode")
    if (airplane != 0) return unavailable

    // Bind only for this call. Never expose the subscription ID to JS or storage.
    val active = SubscriptionManager.getActiveDataSubscriptionId()
    if (!SubscriptionManager.isValidSubscriptionId(active)) return unavailable
    val phone = context.getSystemService(TelephonyManager::class.java)
      ?.createForSubscriptionId(active) ?: return unavailable
    if (phone.simState != TelephonyManager.SIM_STATE_READY) return unavailable
    blockedState(false, phone.isDataEnabled, phone.isNetworkRoaming)?.let {
      return mapOf("state" to it)
    }

    val manager = context.getSystemService(ConnectivityManager::class.java) ?: return unavailable
    watchRoute(context, manager)
    val generation = routeVersion.get()
    val network = manager.activeNetwork
    val route = route(context)
    val selected = SubscriptionManager.getDefaultDataSubscriptionId()
    val home = phone.simOperatorName?.trim()?.takeIf { it.isNotEmpty() }
    val service = if (Build.VERSION.SDK_INT >= 33) {
      phone.getServiceState(TelephonyManager.INCLUDE_LOCATION_DATA_NONE)
    } else {
      phone.serviceState
    }
    val connected = phone.dataState == TelephonyManager.DATA_CONNECTED
    val inService = connected || service?.state == ServiceState.STATE_IN_SERVICE
    val outOfService = !connected && service?.state == ServiceState.STATE_OUT_OF_SERVICE
    val radio = when (phone.dataNetworkType) {
      TelephonyManager.NETWORK_TYPE_LTE -> "LTE"
      TelephonyManager.NETWORK_TYPE_NR -> "NR"
      else -> "unknown"
    }
    val strength = if (inService && includeSignal) signal(context, phone) else null
    val dbm = when (radio) {
      "LTE" -> strength?.getCellSignalStrengths(CellSignalStrengthLte::class.java)?.singleOrNull()?.rsrp
      "NR" -> strength?.getCellSignalStrengths(CellSignalStrengthNr::class.java)?.singleOrNull()?.ssRsrp
      else -> null
    }
    val ageMs = strength?.timestampMillis?.takeIf { it > 0 }?.let { SystemClock.elapsedRealtime() - it }
    val operator = phone.networkOperatorName?.trim()?.takeIf { it.isNotEmpty() }
    if (active != SubscriptionManager.getActiveDataSubscriptionId() || route != route(context) ||
        network != manager.activeNetwork || selected != SubscriptionManager.getDefaultDataSubscriptionId() ||
        Settings.Global.getInt(context.contentResolver, Settings.Global.AIRPLANE_MODE_ON, -1) != 0 ||
        !phone.isDataEnabled || phone.isNetworkRoaming ||
        generation != routeVersion.get()) {
      return unavailable
    }
    val token = UUID.nameUUIDFromBytes("$routeSalt/$active/${network?.networkHandle}/$route/$generation".toByteArray())
    return observation(route, inService, outOfService, dbm, ageMs, radio) + mapOf(
      "operator" to operator,
      "homeOperator" to home,
      "signalAgeMs" to ageMs,
      "simReady" to (selected == active && (route != "cellular" || connected)),
      "routeToken" to token.toString()
    )
  }

  private fun route(context: Context): String {
    val manager = context.getSystemService(ConnectivityManager::class.java) ?: return "unknown"
    val network = manager.activeNetwork ?: return "none"
    val capabilities = manager.getNetworkCapabilities(network) ?: return "unknown"
    return when {
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> "vpn"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) &&
        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN) &&
        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) -> "cellular"
      else -> "unknown"
    }
  }
}
