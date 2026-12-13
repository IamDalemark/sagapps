package expo.modules.radio

internal typealias Diagnostic = Map<String, Any?>

internal fun guarded(granted: Boolean, read: () -> Diagnostic): Diagnostic {
  val unavailable = mapOf("state" to "unavailable")
  if (!granted) return unavailable
  return try {
    read()
  } catch (_: SecurityException) {
    unavailable
  } catch (_: UnsupportedOperationException) {
    unavailable
  } catch (_: IllegalStateException) {
    unavailable
  } catch (_: IllegalArgumentException) {
    unavailable
  }
}

internal fun blockedState(airplane: Boolean, enabled: Boolean, roaming: Boolean): String? = when {
  airplane -> "airplane_mode"
  !enabled -> "data_disabled"
  roaming -> "roaming"
  else -> null
}

// A single diagnostic is never a persisted no-service candidate.
internal fun observation(
  route: String,
  inService: Boolean,
  outOfService: Boolean,
  dbm: Int?,
  ageMs: Long?,
  radio: String = "LTE"
): Diagnostic {
  val range = when (radio) {
    "LTE" -> -140..-43
    "NR" -> -156..-31
    else -> IntRange.EMPTY
  }
  val signal = dbm?.takeIf { inService && ageMs != null && ageMs in 0L..60000L && it in range }
  val state = when {
    outOfService && route == "none" -> "out_of_service"
    !inService -> "unavailable"
    signal == null -> "unknown_signal"
    else -> "available"
  }
  return mapOf(
    "state" to state,
    "radio" to radio,
    "route" to route,
    "signalDbm" to signal,
    "signalType" to signal?.let { if (radio == "NR") "nr_ss_rsrp" else "lte_rsrp" }
  )
}

internal fun canMeasure(level: Int, scale: Int, plugged: Boolean, saver: Boolean): Boolean =
  !saver && scale > 0 && level in 0..scale && (plugged || level.toLong() * 100 >= scale.toLong() * 20)
