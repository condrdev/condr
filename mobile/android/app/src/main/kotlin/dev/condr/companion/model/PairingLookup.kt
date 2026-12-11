package dev.condr.companion.model

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.cloudUrl

/**
 * Condr Cloud's `GET /api/pairing/<slot>` (ADR 0098): the Device id showing a pairing code with
 * that slot. Unsigned, so Condr Cloud does not learn which phone pairs with which.
 */
object PairingLookup {
  /** Condr Cloud answers HTTP 200 with the outcome in `code`, and the Device id with it. */
  @Serializable private data class Reply(val code: String, val device: String? = null)

  private val json = Json { ignoreUnknownKeys = true }

  suspend fun device(
    slot: String,
    cloud: String = cloudUrl(),
    send: Send = Push.Companion::sendOverHttp,
  ): String {
    val answer =
      send("GET", "$cloud/api/pairing/$slot", mapOf("API-Version" to "1"), null)
        ?: throw MobileException.Connection("Condr Cloud could not be reached.")
    val reply =
      runCatching { json.decodeFromString(Reply.serializer(), answer.second) }.getOrNull()
        ?: throw MobileException.Connection("Condr Cloud answered HTTP ${answer.first}.")
    return when {
      reply.code == "200" && reply.device != null -> reply.device
      reply.code == "404" -> throw MobileException.CodeUnknown("no device holds this slot")
      reply.code == "429" ->
        throw MobileException.Connection(
          "Too many codes were looked up from this network; try again in a minute.",
        )
      else -> throw MobileException.Connection("Condr Cloud answered ${reply.code}.")
    }
  }
}
