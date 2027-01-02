package dev.condr.companion.demo

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import dev.condr.companion.model.fileName
import java.io.ByteArrayOutputStream
import kotlin.concurrent.thread
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.ChangedFile
import uniffi.condr_mobile.Chat
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatAnswerOutcome
import uniffi.condr_mobile.ChatAnswered
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatBlockContent
import uniffi.condr_mobile.ChatChanges
import uniffi.condr_mobile.ChatChoice
import uniffi.condr_mobile.ChatColumn
import uniffi.condr_mobile.ChatCommand
import uniffi.condr_mobile.ChatContext
import uniffi.condr_mobile.ChatDiff
import uniffi.condr_mobile.ChatDiffLine
import uniffi.condr_mobile.ChatDiffLineKind
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatEditing
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatFoot
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.ChatInset
import uniffi.condr_mobile.ChatListMarker
import uniffi.condr_mobile.ChatMarker
import uniffi.condr_mobile.ChatModelChoice
import uniffi.condr_mobile.ChatNow
import uniffi.condr_mobile.ChatOffer
import uniffi.condr_mobile.ChatOption
import uniffi.condr_mobile.ChatOptionMeaning
import uniffi.condr_mobile.ChatOrigin
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatPause
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatProblem
import uniffi.condr_mobile.ChatQuestion
import uniffi.condr_mobile.ChatQuestionFormat
import uniffi.condr_mobile.ChatQuestionOption
import uniffi.condr_mobile.ChatQueue
import uniffi.condr_mobile.ChatQueued
import uniffi.condr_mobile.ChatRequest
import uniffi.condr_mobile.ChatRequestContent
import uniffi.condr_mobile.ChatRow
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.ChatRule
import uniffi.condr_mobile.ChatRuleReach
import uniffi.condr_mobile.ChatRunningStep
import uniffi.condr_mobile.ChatSender
import uniffi.condr_mobile.ChatSenderKind
import uniffi.condr_mobile.ChatSent
import uniffi.condr_mobile.ChatStep
import uniffi.condr_mobile.ChatStepContent
import uniffi.condr_mobile.ChatStepCount
import uniffi.condr_mobile.ChatStepKind
import uniffi.condr_mobile.ChatStepStatus
import uniffi.condr_mobile.ChatStepsLine
import uniffi.condr_mobile.ChatTodo
import uniffi.condr_mobile.ChatTodoStatus
import uniffi.condr_mobile.ChatWork
import uniffi.condr_mobile.FileChange
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.NoHandle
import uniffi.condr_mobile.RichText
import uniffi.condr_mobile.TextSpan
import uniffi.condr_mobile.TextStyle
import uniffi.condr_mobile.TurnOutcome

/** What `-e chat <state>` shows in the sample Chat, for design review and the UI tests. */
enum class DemoChatState(val id: String) {
  /** Waits for a command to be allowed, then asks a question, then shows its plan. */
  ASKS("asks"),
  EDIT("edit"),
  QUESTION("question"),
  SEVERAL("several"),
  TOGETHER("together"),
  FORM("form"),
  SECRET("secret"),
  PLAN("plan"),
  LONG("long"),
  WORKING("working"),
  ANSWERING("answering"),
  QUEUED("queued"),
  PAUSED("paused"),
  DONE("done"),
  EDITING("editing"),
  TEXT("text"),
  FAILED("failed"),
  LOST("lost"),
  UNCONFIRMED("unconfirmed"),
  MARKS("marks"),
  /** Steps that gave images, one of which is gone. */
  IMAGES("images"),
  /** A Turn of a great many steps. */
  MANY("many"),
  /** The same, and its Agent goes on to write. */
  WRITING("writing"),
  EMPTY("empty"),
  TRUST("trust"),
  MISSING("missing"),
  SIGNIN("signin"),
  OLD("old"),
  HELD("held"),
  GONE("gone"),
  STUCK("stuck"),
  FAILED_START("failedstart"),
  UPDATING("updating"),
  RESTORING("restoring"),
  UNREACHED("unreached"),

  /** A Member's of the sample group chat, and two in which it asks for something. */
  MEMBER("member"),
  MIGRATE("migrate"),
  FIXTURE("fixture");

  companion object {
    fun named(id: String?): DemoChatState = entries.firstOrNull { it.id == id } ?: ASKS
  }
}

/**
 * The sample Chat: what is asked in it can be answered and what is written shows, and none of it
 * goes anywhere. `changed` hears that there is something to take, and what the Agent does by now.
 */
class DemoChat(shown: DemoChatState, private val changed: (AgentStatus) -> Unit) : Chat(NoHandle) {
  private val lock = Any()
  private val state = DemoTalk.state(shown)
  @Volatile private var left = false

  init {
    if (shown == DemoChatState.WRITING) thread(isDaemon = true) { write() }
  }

  /** Writes one answer after another, a few words at a time. */
  private fun write() {
    var at = 0
    while (!left) {
      Thread.sleep(100)
      change { writes(at / 40, (0..at % 40).joinToString { "word $it of the answer" }) }
      at += 1
    }
  }

  val status: AgentStatus
    get() =
      synchronized(lock) {
        val phase = state.now.phase
        when {
          state.requests.isNotEmpty() -> AgentStatus.BLOCKED
          state.now.running -> AgentStatus.WORKING
          phase is ChatPhase.Problem ->
            if (phase.kind == ChatProblem.FOLDER_NOT_TRUSTED) AgentStatus.BLOCKED
            else AgentStatus.ERROR
          (state.rows.lastOrNull()?.content as? ChatRowContent.Outcome)?.outcome ==
            TurnOutcome.FAILED -> AgentStatus.ERROR
          else -> AgentStatus.IDLE
        }
      }

  val empty: Boolean
    get() = synchronized(lock) { state.now.empty }

  private fun <T> change(change: DemoTalk.State.() -> T): T {
    val answer = synchronized(lock) { state.change() }
    changed(status)
    return answer
  }

  // What there is

  override fun take(): ChatChanges =
    synchronized(lock) {
      ChatChanges(
        order = state.rows.map { it.id },
        rows = state.rows.toList(),
        grown = emptyList(),
        now = state.now,
        queue = state.queue,
        requests = state.requests,
        offer = DemoTalk.offer,
        steps = true,
      )
    }

  override fun steps(row: String): List<ChatStep> =
    synchronized(lock) { state.steps[row].orEmpty() }

  override fun step(id: String): ChatStepContent? {
    val step =
      synchronized(lock) { state.steps.values.flatten().firstOrNull { it.id == id } } ?: return null
    return DemoTalk.whole(step)
  }

  override fun changedFile(turn: String, path: String): List<ChatDiff> = listOf(DemoTalk.diff(path))

  override fun text(row: String): String? =
    synchronized(lock) {
      when (val content = state.rows.firstOrNull { it.id == row }?.content) {
        is ChatRowContent.Message ->
          content.parts.filterIsInstance<ChatPart.Text>().joinToString("") { it.text }
        is ChatRowContent.Answer -> content.blocks.joinToString("\n\n") { it.plain() }
        else -> null
      }
    }

  override fun image(id: String): ByteArray {
    synchronized(lock) { state.images[id] }
      ?.let {
        return it
      }
    if (id == "shot-gone") throw MobileException.Refused("it was removed")
    // Those of a phone among those of a window.
    val (width, height) = if (id.endsWith("phone")) 500 to 900 else 900 to 700
    val picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    val paint =
      Paint().apply {
        shader =
          LinearGradient(
            0f,
            0f,
            900f,
            700f,
            0xFF5856D6.toInt(),
            0xFF30B0C7.toInt(),
            Shader.TileMode.CLAMP,
          )
      }
    Canvas(picture).drawPaint(paint)
    return ByteArrayOutputStream()
      .also { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
      .toByteArray()
  }

  // What is done to it

  override fun answer(request: String, answer: ChatAnswer) = change {
    if (requests.none { it.id == request }) return@change
    // What is refused leads nowhere, but a question put aside does.
    if (answer is ChatAnswer.Deny || (answer as? ChatAnswer.Option)?.id == "no")
      if (request != "question") next = emptyList()
    requests = requests.filter { it.id != request }
    if (requests.isNotEmpty()) return@change
    requests = next.take(1)
    next = next.drop(1)
    if (requests.isEmpty()) finish()
  }

  override fun wholeRequest(request: String) {}

  override fun send(parts: List<ChatPart>, steer: Boolean): ChatSent = change {
    if (now.running && !steer) {
      count += 1
      queue =
        queue.copy(
          messages =
            queue.messages +
              ChatQueued("queued$count", parts, cut = false, null, command = false, edits = null),
        )
      return@change ChatSent.Queued((queue.messages.size - 1).toUInt())
    }
    receive(parts)
    ChatSent.Delivered
  }

  /** What is under way has left something running, which is asked about. */
  override fun sendEdited(row: String, parts: List<ChatPart>, endOthers: Boolean): ChatSent {
    if (!endOthers && synchronized(lock) { state.now.running })
      throw MobileException.OtherProcesses("vite")
    return change {
      goBack(row)
      receive(parts)
      ChatSent.Delivered
    }
  }

  override fun filesStay(row: String): Boolean =
    synchronized(lock) {
      state.rows.dropWhile { it.id != row }.any { it.content is ChatRowContent.Files }
    }

  override fun fork(row: String): ULong = throw MobileException.Refused(DemoClient.REFUSAL)

  override fun takeBack(message: String): List<ChatPart> = change {
    unqueue(message)?.parts ?: emptyList()
  }

  override fun sendNow(message: String): Unit = change {
    unqueue(message)?.let { add(DemoTalk.message(it.parts)) }
  }

  override fun sendAgain(message: String): ChatSent = change {
    rows.replaceAll { row ->
      val content = row.content
      if (content is ChatRowContent.Message && content.unconfirmed)
        row.copy(content = content.copy(unconfirmed = false))
      else row
    }
    ChatSent.Delivered
  }

  override fun interrupt() = change {
    rest()
    add(DemoTalk.outcome(TurnOutcome.INTERRUPTED))
    if (queue.messages.isNotEmpty())
      queue = queue.copy(paused = ChatPause.INTERRUPTED, goesOn = true)
  }

  override fun stopStep(step: String) = change { stop(step) }

  override fun goOn() = change {
    now = now.copy(phase = ChatPhase.Ready)
    rows.replaceAll { row ->
      val content = row.content
      if (content is ChatRowContent.Outcome) row.copy(content = content.copy(goesOn = false))
      else row
    }
    val waiting = queue.messages
    queue = ChatQueue(emptyList(), null, false)
    for (message in waiting) {
      message.edits?.let(::goBack)
      receive(message.parts)
    }
  }

  override fun trustFolder() = change { now = now.copy(phase = ChatPhase.Ready) }

  override fun setAgent(agent: String) {}

  override fun setMode(mode: String) = change { now = now.copy(mode = mode) }

  override fun setModel(model: String) = change { now = now.copy(model = model) }

  override fun setEffort(effort: String) = change { now = now.copy(effort = effort) }

  override fun setFast(on: Boolean) = change { now = now.copy(fast = on) }

  override fun setUltracode(on: Boolean) = change { now = now.copy(ultracode = on) }

  override fun loadEarlier() {}

  override fun leave() {
    left = true
  }

  override fun searchFiles(query: String): List<ChatFile> =
    listOf(
        ChatFile("crates/condr-gui/src/app/preview_pane.rs", false),
        ChatFile("crates/condr-gui/src/app/diff_pane.rs", false),
        ChatFile("crates/condr-client/src", true),
        ChatFile("docs/code-organization.md", false),
      )
      .filter { it.path.contains(query, ignoreCase = true) }

  override fun uploadImage(image: ByteArray, mime: String, name: String?): ChatPart =
    synchronized(lock) {
      state.count += 1
      val id = "image${state.count}"
      state.images[id] = image
      ChatPart.Image(ChatImage(id, mime, name, image.size.toULong()))
    }

  override fun uploadFile(path: String): ChatPart =
    ChatPart.File("~/project/condr/.condr/drops/${fileName(path)}")
}

internal fun ChatBlock.plain(): String =
  when (val content = content) {
    is ChatBlockContent.Paragraph -> content.text.text
    is ChatBlockContent.Heading -> content.text.text
    is ChatBlockContent.Code -> content.text
    is ChatBlockContent.Table ->
      (listOf(content.header) + content.rows).joinToString("\n") { row ->
        row.joinToString("\t") { it.text }
      }
    is ChatBlockContent.Rule -> "---"
  }

/** What is said in the sample Chat, as iOS's `DemoChat.swift` has it. */
internal object DemoTalk {
  val start: ULong = (System.currentTimeMillis() - 240_000).toULong()

  class State(var now: ChatNow) {
    val rows = ArrayList<ChatRow>()
    var queue = ChatQueue(emptyList(), null, false)
    var requests: List<ChatRequest> = emptyList()

    /** What it asks once those are answered. */
    var next: List<ChatRequest> = emptyList()

    /** Those of each row. */
    val steps = HashMap<String, List<ChatStep>>()
    val images = HashMap<String, ByteArray>()
    var count = 0

    fun add(content: ChatRowContent) {
      count += 1
      rows.add(ChatRow("row$count", content))
    }

    /** A row of `did`, told by the one there is to tell of or by `counts`. */
    fun add(
      vararg did: ChatStep,
      counts: List<ChatStepCount> = emptyList(),
      failed: Int = 0,
      now: ChatWork? = null,
    ) {
      val told = did.firstOrNull { it.kind != ChatStepKind.THOUGHT } ?: did[0]
      add(
        ChatRowContent.Steps(
          if (counts.isEmpty()) ChatStepsLine.Step(told)
          else ChatStepsLine.Group(did[0].kind, null, counts, failed.toUInt()),
          atWork = now != null,
          if (now != null || told.status == ChatStepStatus.RUNNING) ChatStepStatus.RUNNING
          else ChatStepStatus.COMPLETED,
          waits = false,
          now,
          did[0].id.takeIf { did.size == 1 },
          did.flatMap { images(it) },
        ),
      )
      steps[rows.last().id] = did.toList()
    }

    /** The answer `at` has come as far as `words`. */
    fun writes(at: Int, words: String) {
      val row =
        ChatRow(
          "writing$at",
          ChatRowContent.Answer(listOf(text(words)), running = true, null, null),
        )
      if (rows.last().id == row.id) rows[rows.lastIndex] = row else rows.add(row)
    }

    /** The Turn under way ends, and with it what only a present one shows. */
    fun endTurn(status: ChatStepStatus = ChatStepStatus.INTERRUPTED) {
      now =
        now.copy(
          running = false,
          working = false,
          steers = false,
          handsOver = true,
          todo = emptyList(),
        )
      rows.removeAll { it.content is ChatRowContent.Running }
      rows.replaceAll { row ->
        val content = row.content
        if (content !is ChatRowContent.Steps || !content.atWork) return@replaceAll row
        val step = steps.getValue(row.id)[0].copy(status = status, endedAt = start + 24_000u)
        steps[row.id] = listOf(step)
        val line = ChatStepsLine.Step(step)
        row.copy(content = content.copy(line, atWork = false, status, now = null))
      }
    }

    /** This subagent or background task alone. */
    fun stop(step: String) {
      now =
        now.copy(
          subagents = now.subagents.filter { it.step != step },
          background = now.background.filter { it.step != step },
        )
      val at = rows.indexOfFirst { steps[it.id]?.singleOrNull()?.id == step }
      val content = rows.getOrNull(at)?.content as? ChatRowContent.Steps ?: return
      val status = ChatStepStatus.INTERRUPTED
      val stopped = steps.getValue(rows[at].id)[0].copy(status = status, endedAt = start + 200_000u)
      steps[rows[at].id] = listOf(stopped)
      val line = ChatStepsLine.Step(stopped)
      rows[at] = rows[at].copy(content = content.copy(line, atWork = false, status, now = null))
    }

    fun unqueue(message: String): ChatQueued? {
      val queued = queue.messages.firstOrNull { it.id == message }
      queue = queue.copy(messages = queue.messages.filter { it.id != message })
      return queued
    }

    fun receive(parts: List<ChatPart>) {
      now = now.copy(empty = false, suggestion = emptyList())
      add(message(parts))
      add(
        answer(
          text("This is sample data, so nothing was sent. Pair a computer to start a chat."),
        ),
      )
    }

    /** It does nothing and asks nothing any more. */
    fun rest(status: ChatStepStatus = ChatStepStatus.INTERRUPTED) {
      endTurn(status)
      requests = emptyList()
      next = emptyList()
    }

    /** Lets go of a message and of all that came after it. */
    fun goBack(row: String) {
      rest()
      val at = rows.indexOfFirst { it.id == row }
      if (at >= 0) rows.subList(at, rows.size).clear()
    }

    /** What it was doing is done. */
    fun finish() {
      rest(ChatStepStatus.COMPLETED)
      now = now.copy(suggestion = listOf(ChatPart.Text("Commit this and open a pull request")))
      add(edited2)
      add(*checked, counts = listOf(count(ChatStepKind.RUN, 3)), failed = 1)
      add(refused)
      add(result)
      add(changes)
    }
  }

  private fun now(phase: ChatPhase = ChatPhase.Ready, empty: Boolean = false) =
    ChatNow(
      updating = false,
      ended = null,
      empty = empty,
      earlier = ChatEarlier.Nothing,
      phase = phase,
      running = false,
      todo = emptyList(),
      subagents = emptyList(),
      background = emptyList(),
      stopsSteps = true,
      mode = "edits",
      model = "large",
      effort = "high",
      fast = false,
      ultracode = false,
      context = if (empty) null else ChatContext(44_000u, 200_000u),
      working = false,
      steers = false,
      handsOver = !empty,
      takesImages = true,
      suggestion = emptyList(),
    )

  val offer: ChatOffer =
    ChatOffer(
      modes =
        listOf(
          ChatChoice("ask", "Ask before edits", null),
          ChatChoice("edits", "Accept edits", null),
          ChatChoice("plan", "Plan", null),
        ),
      models =
        listOf("Large" to "For hard problems", "Small" to "For quick answers").map { (name, about)
          ->
          ChatModelChoice(
            name.lowercase(),
            name,
            about,
            listOf("Low", "Medium", "High").map { ChatChoice(it.lowercase(), it, null) },
            fast = ChatChoice("fast", "Fast", null).takeIf { name == "Large" },
            takesImages = true,
          )
        },
      commands =
        listOf(
          ChatCommand("review", "Review the changes in this branch", "[pull request]", false),
          ChatCommand("compact", "Shorten the conversation so far", "[instructions]", false),
          ChatCommand("clear", null, null, true),
          ChatCommand("model", null, null, true),
          ChatCommand("effort", null, null, true),
          ChatCommand("fast", null, null, true),
        ),
      compacts = true,
      ultracode = true,
    )

  private val todo =
    listOf(
      ChatTodo("Find where the content is dropped", ChatTodoStatus.COMPLETED),
      ChatTodo("Keep it until the new one is here", ChatTodoStatus.COMPLETED),
      ChatTodo("Do the same in the Diff Pane", ChatTodoStatus.RUNNING),
      ChatTodo("Add a test for a reconnect", ChatTodoStatus.PENDING),
      ChatTodo("Run clippy", ChatTodoStatus.PENDING),
    )

  private fun step(
    id: String,
    kind: ChatStepKind,
    title: String,
    seconds: Int = 0,
    status: ChatStepStatus = ChatStepStatus.COMPLETED,
    added: Int = 0,
    deleted: Int = 0,
    exit: Int? = null,
    answer: ChatAnswered? = null,
  ) =
    ChatStep(
      id,
      kind,
      "",
      title,
      status,
      start,
      if (status == ChatStepStatus.RUNNING) null else start + (seconds * 1000).toULong(),
      added.toUInt(),
      deleted.toUInt(),
      exit,
      answer,
    )

  private fun count(kind: ChatStepKind, count: Int) = ChatStepCount(kind, "", count.toUInt())

  private val looked =
    arrayOf(
      step("thought", ChatStepKind.THOUGHT, "", 4),
      step("read", ChatStepKind.READ, "crates/condr-gui/src/app/preview_pane.rs"),
    )

  private val edited1 =
    step(
      "edit",
      ChatStepKind.EDIT,
      "crates/condr-gui/src/app/preview_pane.rs",
      added = 3,
      deleted = 2,
    )

  private val edited2 =
    step(
      "edit2",
      ChatStepKind.EDIT,
      "crates/condr-gui/src/app/diff_pane.rs",
      added = 2,
      deleted = 1,
    )

  private val checked =
    arrayOf(
      step("test", ChatStepKind.RUN, "cargo test -p condr-gui preview_pane", 24, exit = 0),
      step(
        "clippy",
        ChatStepKind.RUN,
        "cargo clippy --all-targets",
        11,
        ChatStepStatus.FAILED,
        exit = 101,
      ),
      step("clippy2", ChatStepKind.RUN, "cargo clippy --all-targets", 9, exit = 0),
    )

  private val shots =
    listOf("before", "after", "phone", "gone", "light")
      .map { step("shot-$it", ChatStepKind.READ, "/tmp/shots/$it.png") }
      .toTypedArray()

  /** What a step showed. */
  private fun images(step: ChatStep): List<ChatImage> =
    if (step.id.startsWith("shot-"))
      listOf(ChatImage(step.id, "image/png", fileName(step.title), 8_000u))
    else emptyList()

  private val refused =
    step(
      "refused",
      ChatStepKind.PERMISSION,
      "git push origin preview-reconnect",
      answer = ChatAnswered(ChatAnswerOutcome.DENIED, null, "Not before the tests pass on Linux."),
    )

  private val running =
    step(
      "running",
      ChatStepKind.RUN,
      "cargo test -p condr-gui preview_pane",
      status = ChatStepStatus.RUNNING,
    )

  /** A command that goes on whatever its Turn does. */
  private val serving = ChatRunningStep("serve", "Run the dev server", stopping = false)

  fun whole(step: ChatStep): ChatStepContent {
    val content =
      ChatStepContent(
        step,
        blocks = emptyList(),
        input = "",
        output = "",
        diffs = emptyList(),
        images = images(step),
        todo = emptyList(),
        request = null,
        steps = emptyList(),
        cut = null,
      )
    return when (step.kind) {
      ChatStepKind.THOUGHT ->
        content.copy(
          blocks =
            listOf(
              text(
                "The Pane drops its content as soon as a Bootstrap comes and draws the new one a moment later. Keeping the old content until then should be enough.",
              ),
            ),
        )
      ChatStepKind.EDIT -> content.copy(diffs = listOf(diff(step.title)))
      ChatStepKind.RUN ->
        content.copy(
          input = step.title,
          output =
            if (step.id == serving.step)
              "ready in 420 ms\n\nLocal  http://localhost:4321/\nGET / 200 in 38 ms\n"
            else if (step.exitCode == 101)
              "error: unused variable: `resumed`\n  --> crates/condr-client/src/model.rs:88:13\n"
            else
              """
              running 4 tests
              test preview_pane::tests::keeps_scroll_after_replace ... ok
              test preview_pane::tests::marks_stale_on_reconnect ... ok
              test preview_pane::tests::drops_stale_after_answer ... ok
              test preview_pane::tests::shows_images_from_server ... ok

              test result: ok. 4 passed; 0 failed; finished in 0.41s
              """
                .trimIndent(),
        )
      ChatStepKind.SUBAGENT ->
        content.copy(
          input = "Look for other Panes that clear their content on a Bootstrap.",
          steps = listOf(looked[1], edited1),
        )
      ChatStepKind.PERMISSION -> content.copy(request = push)
      else -> content.copy(input = step.title)
    }
  }

  fun diff(path: String): ChatDiff {
    val lines =
      listOf(
        ChatDiffLineKind.CONTEXT to "    pub fn apply_bootstrap(&mut self, bootstrap: Bootstrap) {",
        ChatDiffLineKind.REMOVED to "        self.sequence = bootstrap.sequence;",
        ChatDiffLineKind.REMOVED to "        self.content.clear();",
        ChatDiffLineKind.ADDED to "        let resumed = self.epoch == Some(bootstrap.epoch);",
        ChatDiffLineKind.ADDED to "        self.sequence = bootstrap.sequence;",
        ChatDiffLineKind.ADDED to "        self.content.stale = resumed;",
        ChatDiffLineKind.CONTEXT to "        self.session = Some(bootstrap.session);",
        ChatDiffLineKind.GAP to "",
        ChatDiffLineKind.CONTEXT to "    }",
      )
    return ChatDiff(
      ChangedFile(path, FileChange.MODIFIED, 3u, 2u),
      null,
      lines.mapIndexed { index, (kind, text) ->
        ChatDiffLine(kind, (index + 84).toUInt(), (index + 84).toUInt(), text)
      },
    )
  }

  // Text

  /** `text` with its `code` and **bold** parts. */
  fun rich(text: String): RichText {
    val plain = StringBuilder()
    val spans = ArrayList<TextSpan>()
    text.split('`').forEachIndexed { index, part ->
      val code = index % 2 == 1
      val pieces = if (code) listOf(part) else part.split("**")
      pieces.forEachIndexed { inner, piece ->
        val from = plain.length.toUInt()
        plain.append(piece)
        val style = if (code) TextStyle.Code else if (inner % 2 == 1) TextStyle.Bold else null
        if (style != null) spans.add(TextSpan(from, plain.length.toUInt(), style))
      }
    }
    return RichText(plain.toString(), spans)
  }

  private fun block(
    id: Int,
    content: ChatBlockContent,
    insets: List<ChatInset> = emptyList(),
    marker: ChatListMarker? = null,
  ) = ChatBlock(id.toUInt(), insets, marker, content)

  private fun text(words: String, id: Int = 0) = block(id, ChatBlockContent.Paragraph(rich(words)))

  private fun heading(words: String, id: Int, level: Int = 3) =
    block(id, ChatBlockContent.Heading(level.toUByte(), rich(words)))

  private fun item(
    words: String,
    id: Int,
    marker: ChatListMarker = ChatListMarker.Bullet,
    depth: Int = 1,
  ) = block(id, ChatBlockContent.Paragraph(rich(words)), List(depth) { ChatInset.LIST }, marker)

  /** One that ended its Turn after `took` milliseconds, unless that is null. */
  private fun answer(vararg blocks: ChatBlock, cut: ULong? = null, took: ULong? = 192_000u) =
    ChatRowContent.Answer(
      blocks.toList(),
      running = false,
      cut,
      took?.let { ChatFoot(it, start + it, forks = true) },
    )

  fun message(
    parts: List<ChatPart>,
    sender: ChatSender? = null,
    unconfirmed: Boolean = false,
  ) =
    ChatRowContent.Message(
      "message",
      parts,
      sender,
      start,
      steered = false,
      unconfirmed,
      sending = false,
      if (unconfirmed) ChatEditing.NO else ChatEditing.POSSIBLE,
    )

  private val result: ChatRowContent =
    answer(
      text("Fixed. The Pane no longer flickers when it connects again."),
      item(
        "The Preview Pane marks its content as stale and keeps it, scroll position and all, until the new one is here.",
        1,
      ),
      item("The Diff Pane was written the same way, so I changed it too.", 2),
      item("A new test, `marks_stale_on_reconnect`, covers both.", 3),
      text("All tests and clippy pass. I did not run it on Windows.", 4),
    )

  private val changes: ChatRowContent =
    ChatRowContent.Files(
      "then",
      listOf(
        ChangedFile("crates/condr-gui/src/app/preview_pane.rs", FileChange.MODIFIED, 3u, 2u),
        ChangedFile("crates/condr-gui/src/app/diff_pane.rs", FileChange.MODIFIED, 2u, 1u),
      ),
      5u,
      3u,
    )

  // Requests

  private fun request(id: String, content: ChatRequestContent) =
    ChatRequest(id, null, content, blocking = true, whole = true)

  private val yes = ChatOption("yes", ChatOptionMeaning.ALLOW_ONCE, null, null)
  private val no = ChatOption("no", ChatOptionMeaning.DENY_ONCE, null, null)

  private val push =
    request(
      "push",
      ChatRequestContent.Permission(
        ChatStepKind.RUN,
        "Bash",
        "Push the branch",
        null,
        "git push origin preview-reconnect",
        emptyList(),
        listOf(
          yes,
          ChatOption(
            "always",
            ChatOptionMeaning.ALLOW_ALWAYS,
            null,
            ChatRule("git push origin:*", ChatRuleReach.FOLDER, true),
          ),
          no,
        ),
      ),
    )

  private val edit =
    request(
      "edit",
      ChatRequestContent.Permission(
        ChatStepKind.EDIT,
        "Edit",
        "crates/condr-client/src/model.rs",
        null,
        "",
        listOf(diff("crates/condr-client/src/model.rs")),
        listOf(
          yes,
          ChatOption(
            "mode",
            ChatOptionMeaning.ALLOW_ALWAYS,
            "Allow all edits in this conversation",
            null,
          ),
          no,
        ),
      ),
    )

  private val long =
    request(
      "long",
      ChatRequestContent.Permission(
        ChatStepKind.RUN,
        "Bash",
        "Try the change on every platform",
        "It runs outside the sandbox",
        (1..40).joinToString(" &&\n") {
          "cargo test -p condr-gui preview_pane::case_$it --release"
        },
        emptyList(),
        listOf(yes, no),
      ),
    )

  /** What a Member asks, as long ago as it has waited. */
  private fun command(id: String, command: String, at: ULong) =
    request(
        id,
        ChatRequestContent.Permission(
          ChatStepKind.RUN,
          "Bash",
          "",
          null,
          command,
          emptyList(),
          listOf(
            yes,
            ChatOption(
              "always",
              ChatOptionMeaning.ALLOW_ALWAYS,
              null,
              ChatRule("${command.substringBefore(' ')}:*", ChatRuleReach.FOLDER, true),
            ),
            no,
          ),
        ),
      )
      .copy(at = at)

  /** A Member's Chat, which the group wrote to. */
  private fun member(vararg asks: ChatRequest): State {
    val state = State(now())
    state.add(
      message(
        DemoGroupTalk.named(listOf(ChatPart.Text(DemoGroupTalk.FOUND))),
        ChatSender(ChatSenderKind.GROUP, "lead", ChatOrigin.SERVER),
      ),
    )
    state.add(
      looked[1].copy(title = "auth/session.rs"),
    )
    if (asks.isEmpty())
      state.add(answer(text("`return_to` is kept with the session now, paths of this site only.")))
    else {
      state.now = state.now.copy(running = true, working = true, steers = true, handsOver = false)
      state.requests = asks.toList()
    }
    return state
  }

  private fun question(
    id: String,
    text: String,
    options: List<Pair<String, String?>>,
    multiple: Boolean = false,
    secret: Boolean = false,
    required: Boolean = false,
  ) =
    ChatQuestion(
      id,
      null,
      text,
      options.map { (label, about) -> ChatQuestionOption(label, label, about, emptyList()) },
      multiple,
      ownWords = true,
      ChatQuestionFormat.TEXT,
      secret,
      required,
    )

  private val stale =
    question(
      "stale",
      "How should stale content look?",
      listOf(
        "As it always does" to "It lasts less than a second (recommended)",
        "Dimmed" to "As a terminal does while it is disconnected",
        "With a spinner in the title" to "One more state to draw",
      ),
    )

  private val panes =
    question(
      "panes",
      "Which other Panes should do the same?",
      listOf("Diff" to null, "Git Graph" to null, "Files" to null),
      multiple = true,
    )

  private fun questions(vararg questions: ChatQuestion, message: String? = null) =
    request("question", ChatRequestContent.Question(message, questions.toList()))

  private val plan =
    request(
      "plan",
      ChatRequestContent.Plan(
        listOf(
          heading("No flicker on a reconnect", 0),
          item("`preview_pane.rs`: mark the content as stale on a Bootstrap, do not clear it.", 1),
          item("`diff_pane.rs`: the same.", 2),
          item(
            "Test: disconnect, connect again, and the old content stays until the new one comes.",
            3,
          ),
          heading("Left out", 4),
          item("No change to the protocol, no new request.", 5),
        ),
        listOf(yes, ChatOption("edits", ChatOptionMeaning.ALLOW_WITH_EDITS, null, null), no),
      ),
    )

  // The states

  /** The conversation so far, whose last Turn goes on. */
  private fun working(): State {
    val state = State(now())
    state.add(
      message(
        listOf(ChatPart.Text("The Preview Pane flickers when a Device connects again. Why?")),
      ),
    )
    state.add(
      step("thought0", ChatStepKind.THOUGHT, "", 6),
      step("read0", ChatStepKind.READ, "crates/condr-gui/src/app/session.rs"),
    )
    state.add(
      answer(
        text("A Bootstrap clears the Pane before its new content is here:"),
        block(
          1,
          ChatBlockContent.Code(
            "rust",
            "fn settle_bootstrap(&mut self, key: ConnectionKey) {\n    self.preview.clear();           // the old content goes\n    self.request_preview(key, cx);  // the new one comes later\n}\n",
          ),
        ),
        text("There are two ways out:", 2),
        item(
          "**Keep the old content**, marked as stale, until the new one is here. The scroll position stays too.",
          3,
        ),
        item("Show a placeholder. That is simpler, but it still flickers.", 4),
        text("I suggest the first.", 5),
        took = 21_000u,
      ),
    )
    state.add(
      message(
        listOf(
          ChatPart.Image(ChatImage("sample", "image/png", "flicker.png", 8_000u)),
          ChatPart.Text("Do the first, and add a test while you are at it."),
        ),
      ),
    )
    state.add(*looked)
    state.add(edited1)
    state.add(
      answer(
        text(
          "The old content now stays until the new one is here. I am writing the test, and have a subagent look at the other viewers.",
        ),
        took = null,
      ),
    )
    state.add(
      step(serving.step, ChatStepKind.RUN, "npm run dev", status = ChatStepStatus.RUNNING),
    )
    state.add(step("agent", ChatStepKind.SUBAGENT, "Check the other Panes", 38))
    state.add(
      running,
      counts = listOf(count(ChatStepKind.RUN, 1)),
      now = ChatWork.Command(running.title),
    )
    state.add(ChatRowContent.Running(start, held = false))
    state.now =
      state.now.copy(
        running = true,
        todo = todo,
        background = listOf(serving),
        working = true,
        steers = true,
        handsOver = false,
      )
    return state
  }

  private fun asking(vararg requests: ChatRequest): State {
    val state = working()
    state.now = state.now.copy(steers = false)
    state.rows[state.rows.lastIndex] =
      state.rows.last().copy(content = ChatRowContent.Running(start, held = true))
    state.requests = requests.take(1)
    state.next = requests.drop(1)
    return state
  }

  private fun ended(vararg rows: ChatRowContent): State {
    val state = working()
    state.endTurn()
    for (row in rows) state.add(row)
    return state
  }

  private fun trouble(
    kind: ChatProblem,
    message: String = "",
    needed: String? = null,
    found: String? = null,
    pane: ULong? = null,
  ) =
    ChatPhase.Problem(
      kind,
      message,
      needed,
      found,
      pane,
      fillsPage =
        when (kind) {
          ChatProblem.FOLDER_NOT_TRUSTED,
          ChatProblem.NOT_INSTALLED,
          ChatProblem.NOT_SIGNED_IN,
          ChatProblem.TOO_OLD -> true
          else -> false
        },
      canWrite =
        when (kind) {
          ChatProblem.HELD_ELSEWHERE,
          ChatProblem.CONVERSATION_GONE,
          ChatProblem.HANDOVER_FAILED -> false
          else -> true
        },
    )

  private fun done() = working().also { it.finish() }

  /** It writes its last answer. */
  private fun answering(): State {
    val state = working()
    val now = state.now
    state.endTurn(ChatStepStatus.COMPLETED)
    state.now = now
    val words = answer(text("The tests pass. Now the Diff Pane, which was"), took = null)
    state.add(words.copy(running = true))
    state.add(ChatRowContent.Running(start, held = false))
    return state
  }

  private fun many(): State {
    val state = working()
    state.endTurn(ChatStepStatus.COMPLETED)
    for (at in 1..60) {
      val path = "crates/condr-gui/src/app/part$at.rs"
      state.add(
        step("read$at", ChatStepKind.READ, path),
        step("search$at", ChatStepKind.SEARCH, "content.clear"),
        counts = listOf(count(ChatStepKind.READ, 1), count(ChatStepKind.SEARCH, 1)),
      )
      state.add(step("edit-$at", ChatStepKind.EDIT, path, added = 3, deleted = 2))
      if (at % 4 == 0)
        state.add(answer(text("Part $at keeps its content too. On to the next."), took = null))
    }
    state.finish()
    return state
  }

  fun outcome(
    outcome: TurnOutcome,
    detail: String? = null,
    byRestart: Boolean = false,
    goesOn: Boolean = false,
  ) =
    ChatRowContent.Outcome(
      outcome,
      by = null,
      took = if (outcome == TurnOutcome.LOST) null else 192_000u,
      detail,
      byRestart,
      goesOn,
    )

  private fun marker(kind: ChatMarker, text: String = "", by: ChatSender? = null) =
    ChatRowContent.Marker(kind, text, by)

  private fun empty(phase: ChatPhase) = State(now(phase, empty = true))

  private fun troubled(phase: ChatPhase): State {
    val state = ended(result)
    state.now = state.now.copy(phase = phase)
    return state
  }

  private fun queued(paused: Boolean): State {
    val state = if (paused) ended(outcome(TurnOutcome.INTERRUPTED)) else working()
    val instead = listOf(ChatPart.Text("Show a placeholder instead"))
    val kept = ChatQueued("c", instead, false, null, false, edited.id).takeIf { paused }
    state.queue =
      ChatQueue(
        listOfNotNull(
          kept,
          ChatQueued(
            "a",
            listOf(ChatPart.Text("Once the tests pass, commit it with a clear message")),
            false,
            null,
            false,
            null,
          ),
          ChatQueued(
            "b",
            listOf(ChatPart.Text("Then have a look at the Team log")),
            false,
            ChatSender(ChatSenderKind.AGENT, "reviewer", ChatOrigin.CLI),
            false,
            null,
          ),
        ),
        if (paused) ChatPause.INTERRUPTED else null,
        paused,
      )
    return state
  }

  /** The message that [DemoChatState.EDITING] edits. */
  val edited: ChatRow
    get() = state(DemoChatState.EDITING).rows.last { it.content is ChatRowContent.Message }

  fun state(shown: DemoChatState): State =
    when (shown) {
      DemoChatState.ASKS -> asking(push, questions(stale), plan)
      DemoChatState.EDIT -> asking(edit)
      DemoChatState.LONG -> asking(long)
      DemoChatState.QUESTION -> asking(questions(stale))
      DemoChatState.SEVERAL -> asking(questions(stale, panes))
      DemoChatState.TOGETHER -> asking().also { it.requests = listOf(push, edit, questions(stale)) }
      DemoChatState.FORM -> asking(questions(message = "Sign in in the browser, then go on here."))
      DemoChatState.SECRET ->
        asking(
          questions(
            question("token", "Access token", emptyList(), secret = true, required = true),
            message = "The registry asks who you are.",
          ),
        )
      DemoChatState.PLAN -> asking(plan)
      DemoChatState.WORKING -> working()
      DemoChatState.ANSWERING -> answering()
      DemoChatState.QUEUED -> queued(paused = false)
      DemoChatState.PAUSED -> queued(paused = true)
      DemoChatState.DONE -> done().also { it.now = it.now.copy(earlier = ChatEarlier.Dropped) }
      DemoChatState.EDITING -> done()
      DemoChatState.IMAGES ->
        ended().also {
          it.add(*shots, counts = listOf(count(ChatStepKind.READ, shots.size)))
          it.add(result)
        }
      DemoChatState.TEXT -> ended(everyText)
      DemoChatState.FAILED ->
        ended(outcome(TurnOutcome.FAILED, "API Error: 529 Overloaded", goesOn = true))
      DemoChatState.LOST -> ended(outcome(TurnOutcome.LOST, byRestart = true, goesOn = true))
      DemoChatState.UNCONFIRMED ->
        ended(message(listOf(ChatPart.Text("And check the Diff Pane too")), unconfirmed = true))
      DemoChatState.MARKS ->
        ended(
            marker(ChatMarker.COMPACTED),
            marker(
              ChatMarker.MODE_CHANGED,
              "plan",
              ChatSender(ChatSenderKind.USER, null, ChatOrigin.CLI),
            ),
            message(
              listOf(ChatPart.Text("The tests on Linux pass now.")),
              ChatSender(ChatSenderKind.AGENT, "tester", ChatOrigin.CLI),
            ),
            marker(ChatMarker.MODEL_CHANGED, "Small"),
            marker(ChatMarker.PROCESS_LOST),
            ChatRowContent.Unknown("holographic_note"),
            ChatRowContent.Unsupported("mcp/elicit: choose a colour"),
          )
          .also { state ->
            state.rows.replaceAll { row ->
              val content = row.content
              // The person's own come before that.
              if (content is ChatRowContent.Message && content.sender == null)
                row.copy(content = content.copy(editing = ChatEditing.COMPACTED))
              else row
            }
          }
      DemoChatState.MANY,
      DemoChatState.WRITING -> many()
      DemoChatState.EMPTY -> empty(ChatPhase.Ready)
      DemoChatState.TRUST -> empty(trouble(ChatProblem.FOLDER_NOT_TRUSTED))
      DemoChatState.MISSING -> empty(trouble(ChatProblem.NOT_INSTALLED))
      DemoChatState.SIGNIN -> empty(trouble(ChatProblem.NOT_SIGNED_IN, "Run /login in a terminal"))
      DemoChatState.OLD -> empty(trouble(ChatProblem.TOO_OLD, needed = "2.1.0", found = "1.9.3"))
      DemoChatState.HELD -> troubled(trouble(ChatProblem.HELD_ELSEWHERE, pane = 1u))
      DemoChatState.GONE -> troubled(trouble(ChatProblem.CONVERSATION_GONE))
      DemoChatState.STUCK ->
        troubled(trouble(ChatProblem.HANDOVER_FAILED, "The terminal kept the conversation open"))
      DemoChatState.FAILED_START ->
        State(
          now(trouble(ChatProblem.START_FAILED, "The process ended at once with exit code 1")),
        )
      DemoChatState.UPDATING,
      DemoChatState.UNREACHED -> working().also { it.now = it.now.copy(updating = true) }
      DemoChatState.MEMBER -> member()
      DemoChatState.MIGRATE -> member(command("migrate", DemoGroupTalk.MIGRATE, start))
      DemoChatState.FIXTURE -> member(command("fixture", DemoGroupTalk.FIXTURE, start + 1_000u))
      DemoChatState.RESTORING -> State(now(ChatPhase.Starting).copy(earlier = ChatEarlier.Loading))
    }

  /** One of each block an answer can have. */
  private val everyText: ChatRowContent =
    answer(
      heading("What changed", 0, level = 1),
      block(
        1,
        ChatBlockContent.Paragraph(
          RichText(
            "See the pull request, not the old notes, for 断开重连 in detail.",
            listOf(
              TextSpan(8u, 20u, TextStyle.Link("https://condr.dev")),
              TextSpan(26u, 39u, TextStyle.Strikethrough),
              TextSpan(45u, 47u, TextStyle.Bold),
              TextSpan(47u, 49u, TextStyle.Italic),
            ),
          ),
        ),
      ),
      item("First, the model", 2, ChatListMarker.Number(1u)),
      item("its `sequence`", 3, depth = 2),
      item("Then both Panes", 4, ChatListMarker.Number(2u)),
      item("Mark the content as stale", 5, ChatListMarker.Task(true)),
      item("Run it on Windows", 6, ChatListMarker.Task(false)),
      block(
        7,
        ChatBlockContent.Paragraph(
          rich("The scroll position must not move while the old content stays."),
        ),
        listOf(ChatInset.QUOTE),
      ),
      block(
        8,
        ChatBlockContent.Table(
          listOf(ChatColumn.LEADING, ChatColumn.TRAILING, ChatColumn.TRAILING),
          listOf("Pane", "Before", "After").map(::rich),
          listOf(listOf("Preview", "210 ms", "0 ms"), listOf("Diff", "180 ms", "0 ms")).map { row ->
            row.map(::rich)
          },
        ),
      ),
      block(9, ChatBlockContent.Rule),
      text("That is all.", 10),
      cut = 1_300_000u,
    )
}
