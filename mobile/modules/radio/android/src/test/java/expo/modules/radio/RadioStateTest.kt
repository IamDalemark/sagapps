package expo.modules.radio

import org.junit.Assert.assertEquals
import org.junit.Test

class RadioStateTest {
  @Test fun powerGateRequiresKnownPowerAndRespectsCharging() {
    assertEquals(false, canMeasure(19, 100, false, false))
    assertEquals(true, canMeasure(20, 100, false, false))
    assertEquals(true, canMeasure(10, 100, true, false))
    assertEquals(false, canMeasure(100, 100, true, true))
    assertEquals(false, canMeasure(-1, 100, false, false))
  }

  @Test fun permissionGuardSkipsCollectionAndHandlesRevocation() {
    assertEquals("unavailable", guarded(false) { error("must not access telephony") }["state"])
    assertEquals("unavailable", guarded(true) { throw SecurityException() }["state"])
  }

  @Test fun missingSignalDoesNotImplyNoService() {
    assertEquals("unknown_signal", observation("cellular", true, false, null, null)["state"])
    assertEquals("unavailable", observation("none", false, false, null, null)["state"])
    assertEquals("out_of_service", observation("none", false, true, null, null)["state"])
    for (route in listOf("wifi", "vpn", "cellular", "unknown")) {
      assertEquals("unavailable", observation(route, false, true, null, null)["state"])
    }
  }

  @Test fun onlyFreshPlausibleMeasurementsAreReturned() {
    val sample = observation("cellular", true, false, -99, 60000)
    assertEquals("available", sample["state"])
    assertEquals(-99, sample["signalDbm"])
    for (age in listOf(null, -1L, 60001L)) {
      assertEquals(null, observation("cellular", true, false, -99, age)["signalDbm"])
    }
    for (value in listOf(Int.MAX_VALUE, 0, -141)) {
      assertEquals(null, observation("cellular", true, false, value, 0)["signalDbm"])
    }
  }

  @Test fun disabledAndAmbiguousRadiosCannotBecomeOutages() {
    assertEquals("airplane_mode", blockedState(true, false, false))
    assertEquals("data_disabled", blockedState(false, false, false))
    assertEquals("roaming", blockedState(false, true, true))
    assertEquals(null, blockedState(false, true, false))
  }
}
