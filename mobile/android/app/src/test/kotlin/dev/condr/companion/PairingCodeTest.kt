package dev.condr.companion

import dev.condr.companion.model.PairingLookup
import dev.condr.companion.ui.pairing.pairingFailure
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.condr_mobile.MobileException

/** A pairing code (ADR 0098): Condr Cloud's lookup, and each refusal's words and field. */
class PairingCodeTest {
  private val requests = ArrayList<Pair<String, Map<String, String>>>()

  private suspend fun lookUp(answer: Pair<Int, String>?) =
    PairingLookup.device("K7QF", cloud = "https://cloud.test") { method, url, headers, _ ->
      requests.add("$method $url" to headers)
      answer
    }

  @Test
  fun aSlotNamesTheDeviceShowingItWithoutSigning() = runTest {
    assertEquals("desk-id", lookUp(200 to """{"code":"200","device":"desk-id"}"""))
    assertEquals(
      listOf("GET https://cloud.test/api/pairing/K7QF" to mapOf("API-Version" to "1")),
      requests,
    )
  }

  @Test
  fun aSlotNobodyHoldsIsAnUnknownCode() = runTest {
    val error = runCatching { lookUp(200 to """{"code":"404"}""") }.exceptionOrNull()
    assertEquals(MobileException.CodeUnknown::class, error!!::class)
    assertEquals(
      false to "No device is showing this code.",
      pairingFailure(error as Exception, direct = false),
    )
  }

  @Test
  fun anUnreachableCondrCloudIsAConnectionFailure() = runTest {
    val error = runCatching { lookUp(null) }.exceptionOrNull()
    assertEquals(MobileException.Connection::class, error!!::class)
  }

  @Test
  fun eachRefusalIsWordedUnderItsField() {
    val unreachable = MobileException.Connection("connection refused")
    assertEquals(true to "connection refused", pairingFailure(unreachable, direct = true))
    assertEquals(false to "connection refused", pairingFailure(unreachable, direct = false))
    assertEquals(
      false to "This code was entered wrong too many times; show a new one.",
      pairingFailure(MobileException.CodeRetired(""), direct = true),
    )
  }
}
