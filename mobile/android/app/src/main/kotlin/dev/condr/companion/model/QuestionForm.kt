package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatQuestion
import uniffi.condr_mobile.ChatQuestionAnswer
import uniffi.condr_mobile.ChatQuestionFormat

/**
 * What is chosen and written for an Agent's questions, asked one at a time (ADR 0115). Questions
 * and options go by their place, since a vendor's ids might repeat.
 */
class QuestionForm(val questions: List<ChatQuestion>) {
  enum class Problem {
    REQUIRED,
    INTEGER,
    NUMBER,
  }

  var at by mutableIntStateOf(0)
    private set

  /** Why the question on show cannot be left yet. */
  var problem: Problem? by mutableStateOf(null)
    private set

  private val chosen = mutableStateMapOf<Int, Set<Int>>()
  private val words = mutableStateMapOf<Int, String>()

  val question: ChatQuestion
    get() = questions[at]

  /** Whether the question on show has an answer, so that Next stands where Skip did. */
  val answered: Boolean
    get() = given(at).isNotEmpty()

  val isLast: Boolean
    get() = at == questions.lastIndex

  fun isChosen(option: Int) = option in chosen[at].orEmpty()

  fun words(): String = words[at].orEmpty()

  /** One of several, or the only one, whose own words then no longer count. */
  fun choose(option: Int) {
    problem = null
    val now = chosen[at].orEmpty()
    if (question.multiple) chosen[at] = if (option in now) now - option else now + option
    else {
      chosen[at] = if (option in now) emptySet() else setOf(option)
      words.remove(at)
    }
  }

  fun write(text: String) {
    problem = null
    words[at] = text
    if (!question.multiple && text.isNotBlank()) chosen.remove(at)
  }

  fun back() {
    problem = null
    if (at > 0) at -= 1
  }

  /** Goes on to the next question; after the last one returns the whole answer. */
  fun next(): ChatAnswer? {
    problem = check()
    if (problem != null) return null
    if (!isLast) {
      at += 1
      return null
    }
    val answers =
      questions.indices.mapNotNull { index ->
        given(index).takeIf { it.isNotEmpty() }?.let { ChatQuestionAnswer(questions[index].id, it) }
      }
    // Nothing answered at all is the question put aside.
    return if (answers.isEmpty()) ChatAnswer.Deny(null) else ChatAnswer.Answers(answers)
  }

  private fun check(): Problem? {
    if (!answered) return if (question.required) Problem.REQUIRED else null
    val text = words().trim()
    return when {
      text.isEmpty() || !question.takesWords -> null
      question.format == ChatQuestionFormat.INTEGER && text.toBigIntegerOrNull() == null ->
        Problem.INTEGER
      question.format == ChatQuestionFormat.NUMBER && text.toDoubleOrNull()?.isFinite() != true ->
        Problem.NUMBER
      else -> null
    }
  }

  /** The chosen options' ids, then one's own words. */
  private fun given(index: Int): List<String> {
    val question = questions[index]
    val ids =
      question.options.filterIndexed { at, _ -> at in chosen[index].orEmpty() }.map { it.id }
    val own = words[index].orEmpty()
    if (own.isBlank()) return ids
    return ids + if (question.format == ChatQuestionFormat.TEXT) own else own.trim()
  }
}

/** One's own words are taken where they are the only answer there can be, too. */
val ChatQuestion.takesWords: Boolean
  get() = ownWords || options.isEmpty()
