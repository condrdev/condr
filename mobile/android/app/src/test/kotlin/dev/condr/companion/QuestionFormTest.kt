package dev.condr.companion

import dev.condr.companion.model.QuestionForm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatQuestion
import uniffi.condr_mobile.ChatQuestionAnswer
import uniffi.condr_mobile.ChatQuestionFormat
import uniffi.condr_mobile.ChatQuestionOption

/** Answering an Agent's questions one at a time (ADR 0115). */
class QuestionFormTest {
  private fun question(
    id: String,
    vararg options: String,
    multiple: Boolean = false,
    ownWords: Boolean = true,
    format: ChatQuestionFormat = ChatQuestionFormat.TEXT,
    required: Boolean = false,
  ) =
    ChatQuestion(
      id,
      null,
      "$id?",
      options.map { ChatQuestionOption(it, it, null, emptyList()) },
      multiple,
      ownWords,
      format,
      false,
      required,
    )

  @Test
  fun oneChoiceAndOnesOwnWordsTakeEachOthersPlace() {
    val form = QuestionForm(listOf(question("q", "a", "b")))
    assertFalse(form.answered)
    form.choose(0)
    form.choose(1)
    assertFalse(form.isChosen(0))
    form.write("neither")
    assertFalse(form.isChosen(1))
    assertEquals(
      ChatAnswer.Answers(listOf(ChatQuestionAnswer("q", listOf("neither")))),
      form.next(),
    )
    form.choose(0)
    assertEquals("", form.words())
  }

  @Test
  fun severalChoicesGoInTheAgentsOrderWithOnesOwnWordsLast() {
    val form = QuestionForm(listOf(question("q", "a", "b", "c", multiple = true)))
    form.choose(2)
    form.choose(0)
    form.choose(1)
    form.choose(1)
    form.write("and d")
    assertEquals(
      ChatAnswer.Answers(listOf(ChatQuestionAnswer("q", listOf("a", "c", "and d")))),
      form.next(),
    )
  }

  @Test
  fun whatIsSkippedIsLeftOutAndNothingAtAllIsADismissal() {
    val form = QuestionForm(listOf(question("q1", "a"), question("q2", "a")))
    assertNull(form.next())
    assertTrue(form.isLast)
    assertEquals(ChatAnswer.Deny(null), form.next())
    form.choose(0)
    assertEquals(ChatAnswer.Answers(listOf(ChatQuestionAnswer("q2", listOf("a")))), form.next())
    form.back()
    assertFalse(form.answered)
  }

  @Test
  fun anAnswerThatIsNeededOrANumberIsAskedForAgain() {
    val form =
      QuestionForm(
        listOf(question("n", format = ChatQuestionFormat.INTEGER, required = true)),
      )
    assertNull(form.next())
    assertEquals(QuestionForm.Problem.REQUIRED, form.problem)
    form.write("1.5")
    assertNull(form.problem)
    assertNull(form.next())
    assertEquals(QuestionForm.Problem.INTEGER, form.problem)
    form.write(" 15 ")
    assertEquals(ChatAnswer.Answers(listOf(ChatQuestionAnswer("n", listOf("15")))), form.next())
  }
}
