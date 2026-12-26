package dev.condr.companion

import dev.condr.companion.model.PastList
import dev.condr.companion.model.days
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.condr_mobile.AgentChoice
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.PastConversation
import uniffi.condr_mobile.PastConversationFailure
import uniffi.condr_mobile.PastConversations

/** Past conversations, page by page and by day (ADR 0115). */
class PastListTest {
  private val zone = ZoneId.of("Asia/Shanghai")
  private val agent = AgentChoice("claude", "Claude", chat = true)

  private fun past(session: String, hour: Int = 9, day: Int = 5) =
    PastConversation(
      agent,
      session,
      session,
      "/src",
      "src",
      false,
      null,
      ZonedDateTime.of(2026, 3, day, hour, 0, 0, 0, zone).toInstant().toEpochMilli().toULong(),
      null,
    )

  @Test
  fun pagesFollowEachOtherAndOneThatMovedUpShowsOnce() = runTest {
    val asked = ArrayList<String?>()
    val failure = PastConversationFailure(AgentChoice("codex", "Codex", true), "no list")
    val list = PastList { after ->
      asked.add(after)
      if (after == null) PastConversations(listOf(past("a"), past("b")), "2", listOf(failure))
      else PastConversations(listOf(past("b"), past("c")), null, listOf(failure))
    }
    list.more()
    assertFalse(list.isWhole)
    list.more()
    list.more()
    assertEquals(listOf(null, "2"), asked)
    assertEquals(listOf("a", "b", "c"), list.conversations.map { it.session })
    assertEquals(listOf(failure), list.failures)
    assertTrue(list.isWhole)
  }

  @Test
  fun aFailureIsShownAndNotAskedForInALoop() = runTest {
    var asked = 0
    val list = PastList {
      asked += 1
      throw MobileException.Connection("offline")
    }
    list.more()
    list.more()
    assertEquals(1, asked)
    assertEquals("offline", list.problem)
    assertFalse(list.loading)
  }

  @Test
  fun aRetryGoesOnFromThePageThatFailed() = runTest {
    var offline = false
    val list = PastList { after ->
      if (offline) throw MobileException.Connection("offline")
      PastConversations(listOf(past(after ?: "first")), "next".takeIf { after == null }, listOf())
    }
    list.more()
    offline = true
    list.more()
    offline = false
    list.retry()
    assertNull(list.problem)
    assertEquals(listOf("first", "next"), list.conversations.map { it.session })
  }

  @Test
  fun aDayIsThePhonesOwn() {
    val days = days(listOf(past("late", 1), past("early", 0), past("before", 23, 4)), zone)
    assertEquals(
      listOf(LocalDate.of(2026, 3, 5) to 2, LocalDate.of(2026, 3, 4) to 1),
      days.map { it.key to it.value.size },
    )
  }
}
