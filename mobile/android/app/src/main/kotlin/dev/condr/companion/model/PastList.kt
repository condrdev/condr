package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.PastConversation
import uniffi.condr_mobile.PastConversationFailure
import uniffi.condr_mobile.PastConversations

/** Past conversations of one scope and search, page by page (ADR 0115). */
class PastList(private val load: suspend (after: String?) -> PastConversations) {
  var conversations: List<PastConversation> by mutableStateOf(emptyList())
    private set

  /** The Agents whose own list failed, which leaves the others' alone. */
  var failures: List<PastConversationFailure> by mutableStateOf(emptyList())
    private set

  /** Why nothing came at all, until it is asked for again. */
  var problem: String? by mutableStateOf(null)
    private set

  var loading by mutableStateOf(false)
    private set

  /** There is no page after the ones here. */
  var isWhole by mutableStateOf(false)
    private set

  /** Where the page after the ones here starts. */
  var next: String? by mutableStateOf(null)
    private set

  suspend fun more() {
    if (loading || isWhole || problem != null) return
    loading = true
    try {
      val page = load(next)
      // One that moved up meanwhile comes again on the next page.
      conversations =
        (conversations + page.conversations).distinctBy { it.agent.kind to it.session }
      failures = (failures + page.failures).distinct()
      next = page.next
      isWhole = page.next == null
    } catch (failure: MobileException) {
      problem = failure.message
    } finally {
      loading = false
    }
  }

  suspend fun retry() {
    problem = null
    more()
  }
}

/** By the day each was last used, newest first as they come. */
fun days(
  conversations: List<PastConversation>,
  zone: ZoneId = ZoneId.systemDefault(),
): Map<LocalDate, List<PastConversation>> = conversations.groupBy {
  Instant.ofEpochMilli(it.updatedAt.toLong()).atZone(zone).toLocalDate()
}
