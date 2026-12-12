package dev.condr.companion

import dev.condr.companion.model.PairingLookup
import dev.condr.companion.ui.pairing.Typed
import dev.condr.companion.ui.pairing.pairingFailure
import dev.condr.companion.ui.pairing.typedCode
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

  @Test
  fun theCellsTakeACodeInCapitalsAndHandALinkOn() {
    assertEquals(Typed.Code("K7QF2M9X"), typedCode("k7qf-2m9x"))
    assertEquals(Typed.Code("K7QF2M9X"), typedCode(" K7QF 2M9X "))
    assertEquals("eight cells, no more", Typed.Code("K7QF2M9X"), typedCode("K7QF2M9XAB"))
    assertEquals("only the code's own letters and digits", Typed.Code("7"), typedCode("ｋ7é"))
    assertEquals("never 0, 1, I or O", Typed.Code("K7F2M9X"), typedCode("K7OF-2M9X"))
    assertEquals(Typed.Link("p2p://key.secret"), typedCode(" p2p://key.secret\n"))
  }
}
