package expo.modules.radio

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.telephony.CellSignalStrengthLte
import android.telephony.CellSignalStrengthNr
import android.telephony.ServiceState
import android.telephony.SubscriptionManager
import android.telephony.TelephonyManager
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

class RadioModule : Module() {
  override fun definition() = ModuleDefinition {
    Name("SagappsRadio")
    Function("requestId") { java.util.UUID.randomUUID().toString() }
    AsyncFunction("installationPublicKey") { InstallationKey.publicKey() }
    AsyncFunction("signCanonical") { payload: String -> InstallationKey.sign(payload) }
    AsyncFunction("diagnose") {
      val context = appContext.reactContext
      val granted = context?.checkSelfPermission(Manifest.permission.READ_PHONE_STATE) ==
        PackageManager.PERMISSION_GRANTED
      guarded(granted) { diagnose(checkNotNull(context)) }
    }
  }

  @SuppressLint("MissingPermission") // guarded before entry; permission changes fail closed
  private fun diagnose(context: Context): Diagnostic {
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

    val route = route(context)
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
    val strength = if (inService) phone.signalStrength else null
    val dbm = when (radio) {
      "LTE" -> strength?.getCellSignalStrengths(CellSignalStrengthLte::class.java)?.singleOrNull()?.rsrp
      "NR" -> strength?.getCellSignalStrengths(CellSignalStrengthNr::class.java)?.singleOrNull()?.ssRsrp
      else -> null
    }
    val ageMs = strength?.timestampMillis?.takeIf { it > 0 }?.let { SystemClock.elapsedRealtime() - it }
    val operator = phone.networkOperatorName?.trim()?.takeIf { it.isNotEmpty() }
    if (active != SubscriptionManager.getActiveDataSubscriptionId() || route != route(context)) {
      return unavailable
    }
    return observation(route, inService, outOfService, dbm, ageMs, radio) + ("operator" to operator)
  }

  private fun route(context: Context): String {
    val manager = context.getSystemService(ConnectivityManager::class.java) ?: return "unknown"
    val network = manager.activeNetwork ?: return "none"
    val capabilities = manager.getNetworkCapabilities(network) ?: return "unknown"
    return when {
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> "vpn"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
      capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
      else -> "unknown"
    }
  }
}
