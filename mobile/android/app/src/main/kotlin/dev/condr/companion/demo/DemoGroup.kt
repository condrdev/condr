package dev.condr.companion.demo

import dev.condr.companion.model.busy
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.AgentView
import uniffi.condr_mobile.Chat
import uniffi.condr_mobile.ChatAnswerOutcome
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatBlockContent
import uniffi.condr_mobile.ChatEnded
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatOrigin
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatSender
import uniffi.condr_mobile.ChatSenderKind
import uniffi.condr_mobile.ChatStepKind
import uniffi.condr_mobile.Group
import uniffi.condr_mobile.GroupActivity
import uniffi.condr_mobile.GroupAuthor
import uniffi.condr_mobile.GroupChanged
import uniffi.condr_mobile.GroupChanges
import uniffi.condr_mobile.GroupGoes
import uniffi.condr_mobile.GroupMember
import uniffi.condr_mobile.GroupNow
import uniffi.condr_mobile.GroupPause
import uniffi.condr_mobile.GroupQueued
import uniffi.condr_mobile.GroupReplied
import uniffi.condr_mobile.GroupRole
import uniffi.condr_mobile.GroupRow
import uniffi.condr_mobile.GroupRowContent
import uniffi.condr_mobile.GroupSent
import uniffi.condr_mobile.GroupSpeaker
import uniffi.condr_mobile.GroupTaken
import uniffi.condr_mobile.NoHandle
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.TextSpan
import uniffi.condr_mobile.TextStyle

/** What `-e group <state>` shows in the sample group chat, for design review and the UI tests. */
enum class DemoGroupState(val id: String) {
  /** Two Members are at it. */
  WORKING("working"),
  /** Two of them ask. */
  REQUEST("request"),
  /** One asks whether its folder is trusted. */
  TRUST("trust"),
  PAUSED("paused"),
  QUEUED("queued"),
  DONE("done"),
  FAILED("failed"),
  /** One of each other thing that can happen in it. */
  MARKS("marks"),
  EMPTY("empty"),
  ENDED("ended"),
  UPDATING("updating");

  companion object {
    fun named(id: String?): DemoGroupState? = entries.firstOrNull { it.id == id }
  }
}

/**
 * The sample group chat (ADR 0120), in which what is asked can be answered and what is written
 * shows, as in the sample Chat. `changed` hears that there is something to take in it, or in the
 * Chat of the Member it names.
 */
class DemoGroup(shown: DemoGroupState, private val changed: (member: ULong?) -> Unit) :
  Group(NoHandle) {
  private val lock = Any()
  private val state = DemoGroupTalk.state(shown)
  private val asks =
    when (shown) {
      DemoGroupState.REQUEST -> mapOf(62 to DemoChatState.MIGRATE, 64 to DemoChatState.FIXTURE)
      DemoGroupState.TRUST -> mapOf(62 to DemoChatState.TRUST)
      else -> emptyMap()
    }

  /** The Members' Chats, by their Panes. */
  private val chats = HashMap<ULong, DemoChat>()

  private fun <T> change(change: DemoGroupTalk.State.() -> T): T {
    val answer = synchronized(lock) { state.change() }
    changed(null)
    return answer
  }

  /** How the whole of it is, as its Pane says. */
  val agent: AgentView
    get() {
      val now = synchronized(lock) { state.now }
      fun first(status: AgentStatus) = now.members.firstOrNull { it.status == status }
      val told = first(AgentStatus.BLOCKED) ?: first(AgentStatus.ERROR)
      val status =
        when {
          told != null -> told.status
          now.paused != null -> AgentStatus.BLOCKED
          first(AgentStatus.WORKING) != null -> AgentStatus.WORKING
          else -> AgentStatus.IDLE
        }
      val detail = told?.let { listOfNotNull(it.name, it.detail).joinToString(": ") }
      return DemoWorld.agent("claude", status, detail)
    }

  val atWork: List<String>
    get() =
      if (agent.status != AgentStatus.WORKING) emptyList()
      else
        synchronized(lock) {
          state.now.members.filter { it.status == AgentStatus.WORKING }.map { it.name }
        }

  /** The Panes of its Members, as the Workspace has them. */
  val memberPanes: List<PaneView>
    get() =
      synchronized(lock) { state.now.members }
        .map {
          DemoWorld.pane(
              it.pane.toLong(),
              it.name,
              DemoWorld.agent(it.kind, AgentStatus.UNKNOWN),
              chat = true,
            )
            .copy(memberOf = PANE)
        }

  /** A Member was answered, here or on its own page. */
  private fun memberChanged(pane: ULong, status: AgentStatus) {
    val answered =
      synchronized(lock) {
        val member = state.now.members.firstOrNull { it.pane == pane }
        if (member?.status != AgentStatus.BLOCKED || status == AgentStatus.BLOCKED) false
        else {
          member.detail?.removePrefix("Bash: ")?.let {
            state.add(
              GroupRowContent.Answered(
                member.name,
                it,
                ChatAnswerOutcome.ALLOWED,
                GroupAuthor.You,
              ),
            )
          }
          state.set(member.name, AgentStatus.WORKING, DemoGroupTalk.EDITS)
          true
        }
      }
    changed(pane)
    if (answered) changed(null)
  }

  // What there is

  override fun take(): GroupChanges =
    synchronized(lock) { GroupChanges(state.rows.map { it.id }, state.rows.toList(), state.now) }

  override fun text(row: ULong): String? =
    synchronized(lock) {
      when (val content = state.rows.firstOrNull { it.id == row }?.content) {
        is GroupRowContent.Mine -> DemoGroupTalk.words(content.parts)
        is GroupRowContent.Said -> content.blocks.joinToString("\n") { it.plain() }
        else -> null
      }
    }

  override fun goes(parts: List<ChatPart>, replyTo: ULong?): GroupGoes {
    val text = parts.filterIsInstance<ChatPart.Text>().joinToString(" ") { it.text }
    val (names, said) =
      synchronized(lock) {
        state.now.members.map { it.name } to
          state.rows.firstOrNull { it.id == replyTo }?.content as? GroupRowContent.Said
      }
    if (DemoGroupTalk.everyone.any { "@$it" in text }) return GroupGoes.Everyone
    val named = names.filter { "@$it" in text }
    return GroupGoes.To(named.ifEmpty { listOf(said?.by?.name ?: names[0]) })
  }

  override fun member(pane: ULong): Chat =
    synchronized(lock) {
      chats.getOrPut(pane) {
        DemoChat(asks[pane.toInt()] ?: DemoChatState.MEMBER) { memberChanged(pane, it) }
      }
    }

  override fun image(id: String): ByteArray = member(61u).image(id)

  override fun searchFiles(query: String): List<ChatFile> =
    listOf(
        ChatFile("auth/session.rs", false),
        ChatFile("auth/tests/sign_in.rs", false),
        ChatFile("web/src/login", true),
      )
      .filter { it.path.contains(query, ignoreCase = true) }

  override fun uploadImage(image: ByteArray, mime: String, name: String?): ChatPart =
    member(61u).uploadImage(image, mime, name)

  override fun uploadFile(path: String): ChatPart = member(61u).uploadFile(path)

  // What is done to it

  override fun send(parts: List<ChatPart>, replyTo: ULong?, steer: Boolean): GroupSent {
    val goes = goes(parts, replyTo)
    return change {
      val to = (goes as? GroupGoes.To)?.names ?: now.members.map { it.name }
      val waits = now.paused != null || !steer && now.members.any { it.busy }
      if (waits) {
        count += 1
        now = now.copy(queue = now.queue + GroupQueued("queued$count", parts, null, to))
      } else {
        receive(parts, replyTo?.let(::author), to[0])
      }
      GroupSent(to, waits)
    }
  }

  override fun takeBack(message: String): GroupTaken = change {
    val queued = now.queue.firstOrNull { it.id == message }
    now = now.copy(queue = now.queue.filter { it.id != message })
    GroupTaken(queued?.parts.orEmpty(), null)
  }

  override fun reply(row: ULong): GroupReplied? {
    val by = synchronized(lock) { state.author(row) } ?: return null
    return GroupReplied(row, by, listOf(ChatPart.Text(text(row).orEmpty())))
  }

  override fun goOn() = change {
    val waiting = now.queue
    now = now.copy(paused = null, queue = emptyList())
    for (message in waiting) receive(message.parts, null, message.to[0])
  }

  override fun stop() = change {
    for (member in now.members) if (member.busy) set(member.name, AgentStatus.IDLE)
    add(GroupRowContent.Stopped(null, GroupAuthor.You))
    if (now.queue.isNotEmpty()) now = now.copy(paused = GroupPause.Stopped)
  }

  override fun retry(row: ULong) = change {
    val at = rows.indexOfFirst { it.id == row }
    val failed = rows.getOrNull(at)?.content as? GroupRowContent.Failed ?: return@change
    rows[at] = rows[at].copy(content = failed.copy(retries = false))
    set(failed.by.name.orEmpty(), AgentStatus.WORKING)
  }

  override fun addMember(role: String) = change {
    val kind = now.roles.first { it.name == role }.kind
    val name = "$role-${now.members.count { it.name.startsWith(role) } + 1}"
    val pane = now.members.maxOf { it.pane } + 1u
    now = now.copy(members = now.members + DemoGroupTalk.member(name, kind, pane))
    add(GroupRowContent.Joined(name))
  }

  override fun removeMember(member: String) = change {
    now = now.copy(members = now.members.filter { it.name != member })
    add(GroupRowContent.Left(member))
  }

  override fun loadEarlier() {}

  override fun leave() {}

  companion object {
    const val PANE: ULong = 6u
    const val TEAM = "Full-stack team"
  }
}

/** What is said in the sample group chat, as iOS's `DemoGroup.swift` has it. */
internal object DemoGroupTalk {
  /** What the Leader said, which its Members were given. */
  const val FOUND =
    "The reason is in `auth/session.rs`: it drops `return_to` once you are signed in.\n" +
      "@dev keep it with the session, and take only paths of this site.\n" +
      "@test write a case that fails first."
  const val MIGRATE = "sqlx migrate run --database-url postgres://localhost/app_dev"
  const val FIXTURE = "docker compose up -d database"
  val EDITS = GroupActivity(ChatStepKind.EDIT, "auth/session.rs")
  val everyone = listOf("all", "所有人", "全員")

  /** An `@` of a Member. */
  private val mention = Regex("@(lead|dev|review|test|all|所有人|全員)")

  class State(var now: GroupNow) {
    val rows = ArrayList<GroupRow>()
    var count = 0
    private var at = System.currentTimeMillis() - 1_500_000

    fun add(content: GroupRowContent, minutes: Int = 1) {
      at += minutes * 60_000L
      rows.add(GroupRow((rows.lastOrNull()?.id ?: 0u) + 1u, at.toULong(), content))
    }

    fun say(
      name: String,
      words: String,
      reply: String? = null,
      changed: GroupChanged? = null,
      minutes: Int = 1,
    ) =
      add(
        GroupRowContent.Said(
          speaker(name),
          blocks(words),
          reply?.let { GroupAuthor.Other(sender(it)) },
          emptyList(),
          changed,
        ),
        minutes,
      )

    /** Who said what is in `row`. */
    fun author(row: ULong): GroupAuthor? =
      when (val content = rows.firstOrNull { it.id == row }?.content) {
        is GroupRowContent.Said -> GroupAuthor.Other(sender(content.by.name.orEmpty()))
        is GroupRowContent.Mine -> GroupAuthor.You
        else -> null
      }

    fun speaker(name: String): GroupSpeaker {
      val member = now.members.firstOrNull { it.name == name }
      return GroupSpeaker(name, member?.kind, member?.pane, null)
    }

    fun set(
      name: String,
      status: AgentStatus,
      activity: GroupActivity? = null,
      detail: String? = null,
    ) {
      val since = (System.currentTimeMillis() - 72_000).toULong()
      now =
        now.copy(
          members =
            now.members.map {
              if (it.name != name) it
              else {
                val changed = it.copy(status = status, activity = activity, detail = detail)
                changed.copy(since = since.takeIf { changed.busy })
              }
            },
        )
    }

    fun receive(parts: List<ChatPart>, reply: GroupAuthor?, by: String) {
      add(GroupRowContent.Mine(null, named(parts), reply, emptyList()))
      say(
        by,
        "This is sample data, so nothing was sent. Pair a computer to start a chat.",
        minutes = 0,
      )
    }
  }

  fun member(name: String, kind: String, pane: ULong, leader: Boolean = false) =
    GroupMember(
      name,
      leader,
      pane,
      kind,
      DemoWorld.agent(kind, AgentStatus.IDLE).label,
      AgentStatus.IDLE,
      null,
      null,
      null,
      0u,
      awaited = false,
    )

  fun sender(name: String) = ChatSender(ChatSenderKind.TEAM_MEMBER, name, ChatOrigin.SERVER)

  fun words(parts: List<ChatPart>): String =
    parts.joinToString("") {
      when (it) {
        is ChatPart.Text -> it.text
        is ChatPart.Mention -> it.text
        else -> ""
      }
    }

  /** A paragraph for each line of `text`, whose Members are links as the library makes them. */
  private fun blocks(text: String): List<ChatBlock> =
    text.lines().mapIndexed { index, line ->
      val rich = DemoTalk.rich(line)
      val links =
        mention.findAll(rich.text).map {
          val name = it.groupValues[1]
          TextSpan(
            it.range.first.toUInt(),
            it.range.last.toUInt() + 1u,
            TextStyle.Link("condr-member:${if (name in everyone) "" else name}"),
          )
        }
      ChatBlock(
        index.toUInt(),
        emptyList(),
        null,
        ChatBlockContent.Paragraph(rich.copy(spans = rich.spans + links)),
      )
    }

  /** The parts with each Member they name as one of its own. */
  fun named(parts: List<ChatPart>): List<ChatPart> = parts.flatMap { part ->
    if (part !is ChatPart.Text) return@flatMap listOf(part)
    buildList {
      var from = 0
      for (found in mention.findAll(part.text)) {
        if (from < found.range.first)
          add(ChatPart.Text(part.text.substring(from, found.range.first)))
        add(ChatPart.Mention(found.value))
        from = found.range.last + 1
      }
      if (from < part.text.length) add(ChatPart.Text(part.text.substring(from)))
    }
  }

  fun state(shown: DemoGroupState): State {
    val state =
      State(
        GroupNow(
          updating = shown == DemoGroupState.UPDATING,
          ended =
            if (shown == DemoGroupState.ENDED) ChatEnded.Failed("The group chat is gone") else null,
          earlier = false,
          members =
            listOf(
              member("lead", "claude", 61u, leader = true),
              member("dev", "codex", 62u),
              member("review", "claude", 63u),
              member("test", "codex", 64u),
            ),
          roles =
            listOf(
              GroupRole("dev", "codex"),
              GroupRole("review", "claude"),
              GroupRole("test", "codex"),
            ),
          queue = emptyList(),
          paused = null,
        ),
      )
    if (shown == DemoGroupState.EMPTY) return state
    state.add(
      GroupRowContent.Mine(
        null,
        listOf(
          ChatPart.Text(
            "After signing in you always land on the home page, not where you were headed. Find out why and fix it.",
          ),
        ),
        null,
        emptyList(),
      ),
    )
    state.say("lead", FOUND, minutes = 2)
    state.say("test", "The cases are written. All 3 fail for now.", reply = "lead", minutes = 3)
    when (shown) {
      DemoGroupState.WORKING,
      DemoGroupState.UPDATING -> {
        state.set("dev", AgentStatus.WORKING, EDITS)
        state.set("test", AgentStatus.WORKING, GroupActivity(ChatStepKind.RUN, "cargo test"))
      }
      DemoGroupState.REQUEST -> {
        state.set("dev", AgentStatus.BLOCKED, detail = "Bash: $MIGRATE")
        state.set("test", AgentStatus.BLOCKED, detail = "Bash: $FIXTURE")
      }
      DemoGroupState.TRUST -> state.set("dev", AgentStatus.BLOCKED)
      DemoGroupState.QUEUED -> {
        state.set("dev", AgentStatus.WORKING, EDITS)
        val parts = listOf(ChatPart.Text("Put it in the changelog too"))
        state.now =
          state.now.copy(
            members = state.now.members.map { it.copy(awaited = it.name == "dev") },
            queue = listOf(GroupQueued("a", parts, null, listOf("dev"))),
          )
      }
      DemoGroupState.PAUSED -> {
        state.say("dev", "@review changed, have another look.", minutes = 15)
        state.now = state.now.copy(paused = GroupPause.Wakes(50u))
      }
      DemoGroupState.DONE -> done(state)
      DemoGroupState.FAILED -> {
        state.add(
          GroupRowContent.Failed(
            state.speaker("dev"),
            "API Error: 529 Overloaded",
            retries = true,
          ),
        )
        state.set("dev", AgentStatus.ERROR)
      }
      DemoGroupState.MARKS -> marks(state)
      DemoGroupState.ENDED,
      DemoGroupState.EMPTY -> {}
    }
    return state
  }

  private fun done(state: State) {
    state.add(
      GroupRowContent.Answered("dev", MIGRATE, ChatAnswerOutcome.ALLOWED, GroupAuthor.You),
    )
    state.say("dev", "@review changed, have a look.", changed = GroupChanged(2u, 42u, 6u))
    state.add(GroupRowContent.Silent("test"))
    state.say("review", "Nothing to add.", reply = "dev", minutes = 2)
    state.say("lead", "Fixed: after signing in you go on to the page you came from.", minutes = 2)
    state.add(
      GroupRowContent.Mine(
        null,
        named(listOf(ChatPart.Text("@dev commit it, please"))),
        GroupAuthor.Other(sender("dev")),
        listOf("dev"),
      ),
    )
  }

  private fun marks(state: State) {
    val reviewer = ChatSender(ChatSenderKind.AGENT, "nightly", ChatOrigin.CLI)
    state.add(GroupRowContent.Joined("test-2"))
    state.add(GroupRowContent.Left("test-2"))
    state.add(GroupRowContent.Stopped("dev", GroupAuthor.You))
    state.add(GroupRowContent.Stopped(null, null))
    state.add(
      GroupRowContent.Mine(
        reviewer,
        named(listOf(ChatPart.Text("@all the nightly build is red."))),
        null,
        emptyList(),
      ),
    )
    state.add(GroupRowContent.Unknown)
  }
}
