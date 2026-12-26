package dev.condr.companion.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.QuestionForm
import dev.condr.companion.model.takesWords
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatQuestionFormat

/** The Agent's questions, one on show at a time, with the way back and on (ADR 0115). */
@Composable
fun QuestionPage(
  message: String?,
  form: QuestionForm,
  busy: Boolean,
  squeezed: Boolean,
  answer: (ChatAnswer) -> Unit,
) {
  Asked(
    { questions(message, form) },
    least = if (squeezed) 0.6f else LEAST_ASKED,
  ) {
    QuestionAnswers(form, busy, answer)
  }
}

private fun LazyListScope.questions(message: String?, form: QuestionForm) {
  val question = form.question
  if (!message.isNullOrBlank() && form.at == 0)
    item(key = "message") {
      Text(
        message.trim(),
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 18.dp, vertical = 6.dp),
      )
    }
  item(key = "question ${form.at}") {
    Text(
      question.text,
      style = MaterialTheme.typography.bodyLarge,
      modifier = Modifier.padding(horizontal = 18.dp).padding(bottom = 10.dp),
    )
  }
  itemsIndexed(question.options, key = { index, _ -> "option ${form.at} $index" }) { index, option
    ->
    OptionRow(
      option.label,
      option.description,
      option.preview,
      chosen = form.isChosen(index),
      multiple = question.multiple,
    ) {
      form.choose(index)
    }
  }
  if (question.takesWords) item(key = "words ${form.at}") { Words(form) }
}

@Composable
private fun QuestionAnswers(form: QuestionForm, busy: Boolean, answer: (ChatAnswer) -> Unit) {
  val question = form.question
  form.problem?.let {
    Text(
      stringResource(
        when (it) {
          QuestionForm.Problem.REQUIRED -> R.string.question_required
          QuestionForm.Problem.INTEGER -> R.string.question_integer
          QuestionForm.Problem.NUMBER -> R.string.question_number
        },
      ),
      style = MaterialTheme.typography.bodySmall,
      color = MaterialTheme.colorScheme.error,
      modifier =
        Modifier.padding(horizontal = 18.dp, vertical = 2.dp).semantics {
          liveRegion = LiveRegionMode.Polite
        },
    )
  }
  Row(
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
  ) {
    if (form.at > 0)
      FilledTonalButton(onClick = form::back, Modifier.weight(1f).heightIn(min = 48.dp)) {
        Text(stringResource(R.string.question_previous))
      }
    else Dismiss(busy, answer)
    Button(
      enabled = !busy && (form.answered || form.questions.size > 1),
      onClick = { form.next()?.let(answer) },
      modifier = Modifier.weight(1f).heightIn(min = 48.dp).testTag("next"),
    ) {
      Text(
        stringResource(
          when {
            form.isLast -> R.string.question_submit
            form.answered || question.required -> R.string.question_next
            else -> R.string.question_skip
          },
        ),
      )
    }
  }
}

@Composable
private fun RowScope.Dismiss(busy: Boolean, answer: (ChatAnswer) -> Unit) {
  FilledTonalButton(
    enabled = !busy,
    onClick = { answer(ChatAnswer.Deny(null)) },
    modifier = Modifier.weight(1f).heightIn(min = 48.dp),
  ) {
    Text(stringResource(R.string.question_dismiss))
  }
}

/** What answers a form that has a message and no question. */
@Composable
fun MessageAnswers(busy: Boolean, answer: (ChatAnswer) -> Unit) {
  Row(
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
  ) {
    Dismiss(busy, answer)
    Button(
      enabled = !busy,
      onClick = { answer(ChatAnswer.Answers(emptyList())) },
      modifier = Modifier.weight(1f).heightIn(min = 48.dp).testTag("next"),
    ) {
      Text(stringResource(R.string.question_submit))
    }
  }
}

@Composable
private fun OptionRow(
  label: String,
  detail: String?,
  preview: List<ChatBlock>,
  chosen: Boolean,
  multiple: Boolean,
  choose: () -> Unit,
) {
  Surface(
    shape = RoundedCornerShape(16.dp),
    color =
      if (chosen) MaterialTheme.colorScheme.secondaryContainer
      else MaterialTheme.colorScheme.surface,
    contentColor = MaterialTheme.colorScheme.onSurface,
    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
  ) {
    Column(
      if (multiple) Modifier.toggleable(chosen, role = Role.Checkbox, onValueChange = { choose() })
      else Modifier.selectable(chosen, role = Role.RadioButton, onClick = choose),
    ) {
      Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.heightIn(min = 56.dp).padding(horizontal = 14.dp, vertical = 8.dp),
      ) {
        if (multiple) Checkbox(chosen, onCheckedChange = null)
        else RadioButton(chosen, onClick = null)
        Column(Modifier.weight(1f)) {
          Text(label, style = MaterialTheme.typography.bodyLarge)
          if (!detail.isNullOrBlank())
            Text(
              detail,
              style = MaterialTheme.typography.bodySmall,
              color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
      }
      if (preview.isNotEmpty()) Preview(preview)
    }
  }
}

/** What an option would look like, to compare them by. */
@Composable
private fun Preview(blocks: List<ChatBlock>) {
  var width by remember { mutableIntStateOf(0) }
  val sideways = remember { Sideways() }
  val pieces = if (width == 0) null else rememberPieces(blocks, width)
  Column(Modifier.fillMaxWidth().padding(bottom = 10.dp).onSizeChanged { width = it.width }) {
    for (piece in pieces.orEmpty()) PieceRow(piece, sideways)
  }
}

@Composable
private fun Words(form: QuestionForm) {
  val question = form.question
  OutlinedTextField(
    value = form.words(),
    onValueChange = form::write,
    label = {
      Text(
        stringResource(
          if (question.options.isEmpty()) R.string.question_answer else R.string.question_other,
        ),
      )
    },
    isError = form.problem != null,
    singleLine = question.secret || question.format != ChatQuestionFormat.TEXT,
    maxLines = if (question.secret) 1 else 5,
    visualTransformation =
      if (question.secret) PasswordVisualTransformation() else VisualTransformation.None,
    keyboardOptions =
      KeyboardOptions(
        keyboardType =
          when {
            question.secret -> KeyboardType.Password
            question.format == ChatQuestionFormat.INTEGER -> KeyboardType.Number
            question.format == ChatQuestionFormat.NUMBER -> KeyboardType.Decimal
            else -> KeyboardType.Unspecified
          },
      ),
    modifier =
      Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).testTag("own words"),
  )
}
