package dev.condr.companion.model

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.condr.companion.R
import dev.condr.companion.persistence.SavedDeviceStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.AgentChoice
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.AgentView
import uniffi.condr_mobile.Change
import uniffi.condr_mobile.ChatEnded
import uniffi.condr_mobile.CompanionInterface
import uniffi.condr_mobile.DeviceView
import uniffi.condr_mobile.Event
import uniffi.condr_mobile.Folder
import uniffi.condr_mobile.FolderListing
import uniffi.condr_mobile.Key
import uniffi.condr_mobile.Listener
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.NewWorkspace
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.PastConversation
import uniffi.condr_mobile.PastConversations
import uniffi.condr_mobile.SavedDevice
import uniffi.condr_mobile.TeamChoice
import uniffi.condr_mobile.TerminalScreen
import uniffi.condr_mobile.WorkspaceView
import uniffi.condr_mobile.WorktreeOptions
import uniffi.condr_mobile.WorktreeRemoval
import uniffi.condr_mobile.pairingSlot

/** A Pane on a Device, as the lists and routes name one. */
@kotlinx.serialization.Serializable data class PaneRef(val address: String, val pane: ULong)

/** One Agent with where it runs, for the lists. */
data class AgentItem(
  val ref: PaneRef,
  /** The Device's name. */
  val device: String,
  val workspace: String,
  val pane: PaneView,
  val agent: AgentView,
)

/**
 * What the library tells the app: the paired Devices, their Workspaces and Agents, the "Needs you"
 * list, and the screen of the one Pane on display (ADR 0039, ADR 0041). It re-reads what `changed`
 * names and turns what it saw change into banners. Every member runs on the main thread; the
 * library is the state and this projects it into Compose (ADR 0048).
 */
class Session(
  private val client: CompanionInterface,
  /** This phone's key, as a Device's Pair device page shows it. */
  val fingerprint: String,
  private val saved: SavedDeviceStore,
  private val alerts: Alerts,
  private val router: Router,
  private val context: Context,
  private val preferences: Preferences,
  /** The Device id showing a pairing code with a slot, from Condr Cloud (ADR 0098). */
  private val findDevice: suspend (String) -> String = { PairingLookup.device(it) },
) {
  var devices: List<DeviceView> by mutableStateOf(client.devices())
    private set

  val workspaces = mutableStateMapOf<String, List<WorkspaceView>>()
  var needsYou by mutableStateOf(client.needsYou())
    private set

  /** The Pane on screen: the one the phone watches and sizes (ADR 0041). */
  var shown: PaneRef? by mutableStateOf(null)
    private set

  /** The shown Pane's screen, once its first full frame arrived. */
  var screen: TerminalScreen? by mutableStateOf(null)
    private set

  /** The Chat in the shown Pane, where that is one (ADR 0115). */
  var chat: OpenChat? by mutableStateOf(null)
    private set

  /** The group chat in the shown Pane, or whose Member's Chat is there (ADR 0120). */
  var group: OpenGroup? by mutableStateOf(null)
    private set

  /** Why the shown Pane's Chat or group chat could not be opened. */
  var chatProblem: ChatEnded? by mutableStateOf(null)
    private set

  /** What is being written in each Chat opened so far, on its way once its page is gone too. */
  private val writings = HashMap<PaneRef, Writing>()

  /** The Panes whose handover was given up here. */
  private val givenUp = HashSet<PaneRef>()

  /** Every Agent's last seen status, to notice the changes worth a banner. */
  private var statuses: Map<PaneRef, AgentView>

  init {
    for (device in devices) workspaces[device.address] = client.workspaces(device.address)
    statuses = agents.associate { it.ref to it.agent }
  }

  /** At least one Device is paired, so the app shows its tabs rather than the welcome. */
  val paired: Boolean
    get() = devices.isNotEmpty()

  // Hearing the library

  /** The library said something changed: read what, on the main thread. */
  fun refresh() {
    for (change in client.takeChanges()) {
      when (change) {
        is Change.Devices -> {
          devices = client.devices()
          for (device in devices) {
            if (device.address !in workspaces) {
              workspaces[device.address] = client.workspaces(device.address)
            }
          }
          val known = devices.map { it.address }.toSet()
          workspaces.keys.filter { it !in known }.forEach { workspaces.remove(it) }
        }
        is Change.NeedsYou -> needsYou = client.needsYou()
        is Change.Device -> workspaces[change.address] = client.workspaces(change.address)
        is Change.Terminal -> {
          if (shown == PaneRef(change.address, change.pane)) {
            screen = client.terminal(change.address, change.pane)
          }
        }
        is Change.Chat -> {
          chat?.takeIf { it.ref == PaneRef(change.address, change.pane) }?.changed()
          // A Member's Chat may be open for what it asks as well.
          group?.takeIf { it.ref.address == change.address }?.memberChanged(change.pane)
        }
        is Change.Group ->
          group?.takeIf { it.ref == PaneRef(change.address, change.pane) }?.changed()
      }
    }
    for (event in client.takeEvents()) {
      when (event) {
        is Event.Error -> alerts.report(event.message)
        is Event.Copied -> copy(event.text)
        is Event.Clipboard -> copy(event.text)
      }
    }
    noticeChanges()
  }

  /** Onto the phone's clipboard. */
  fun copy(text: String) {
    val clipboard = context.getSystemService(ClipboardManager::class.java)
    clipboard.setPrimaryClip(ClipData.newPlainText("Condr", text))
    // From Android 13 on the system confirms a copy itself.
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU)
      alerts.notify(context.getString(R.string.copied))
  }

  /**
   * An Agent elsewhere that came to need you or finished since the last look earns a banner (ADR
   * 0024); one first seen in that state does not, the list shows it.
   */
  private fun noticeChanges() {
    val seen = HashMap<PaneRef, AgentView>()
    for (item in agents) {
      seen[item.ref] = item.agent
      val before = statuses[item.ref] ?: continue
      val status = item.agent.status
      if (!item.agent.calls(before, item.pane.group) || shown == item.ref) continue
      // A Member's Chat is its group's, and shows what that Member needs itself.
      val member = shown?.takeIf { it.address == item.ref.address }?.let(::pane)
      if (
        member?.memberOf == item.ref.pane &&
          (!status.needsYou || item.pane.said?.first == member.name)
      )
        continue
      val title =
        when (status) {
          AgentStatus.BLOCKED -> R.string.agent_needs_you
          AgentStatus.ERROR -> R.string.agent_failed
          else -> R.string.agent_done
        }
      val group = item.pane.group
      alerts.raise(
        Banner(
          ref = item.ref,
          status = status,
          kind = item.agent.kind,
          group = group,
          title = context.getString(title, if (group) item.pane.name else item.agent.label),
          detail =
            listOfNotNull(
                if (item.pane.paused) context.getString(R.string.group_paused)
                else item.pane.name(item.agent.label).takeIf { !group },
                place(item.workspace, item.device),
              )
              .joinToString(" · "),
          quiet = router.showsHome,
        ),
      )
    }
    statuses = seen
  }

  // Lifecycle (ADR 0040)

  /** The app came to the foreground: connect to every Device, each with a fresh Bootstrap. */
  fun resume() = client.resume()

  /**
   * The app is leaving the screen: close every connection now, off the main thread, and return once
   * they are closed.
   */
  suspend fun suspend() = withContext(Dispatchers.IO) { client.suspend() }

  fun networkChanged() = client.networkChanged()

  /**
   * The app is on screen but not active: the shown Pane's focus and size go back until it is active
   * again, and are taken back then (ADR 0041).
   */
  fun setActive(active: Boolean) = client.setActive(active)

  /**
   * The phone's new name (ADR 0040). A Server takes the name each `Hello` carries, so every
   * connection is made again now and each computer lists the phone by it at once.
   */
  suspend fun rename(name: String) {
    client.setName(name)
    suspend()
    resume()
  }

  // Devices

  /**
   * Pairs with the Device an Invite link names (ADR 0040), as the phone named `phoneName`; the
   * handshake runs off the main thread. The Device is kept here under the name its Server gave, and
   * the library connects to it.
   */
  suspend fun pair(link: String, phoneName: String): SavedDevice {
    client.setName(phoneName)
    val device = withContext(Dispatchers.IO) { client.pair(link, null) }
    saved.add(device)
    devices = client.devices()
    workspaces[device.address] = client.workspaces(device.address)
    return device
  }

  /**
   * The link a pairing code stands for (ADR 0098), which [pair] then takes: redeemed Direct at
   * `address`, or without one at the Device Condr Cloud finds by the code's slot. The exchange runs
   * off the main thread.
   */
  suspend fun redeem(code: String, address: String?): String {
    val device = if (address == null) findDevice(pairingSlot(code)) else null
    return withContext(Dispatchers.IO) { client.redeemCode(code, address, device) }
  }

  /** The name this phone shows a Device under from now on; a blank one changes nothing. */
  fun rename(address: String, label: String) {
    val trimmed = label.trim()
    if (trimmed.isEmpty()) return
    client.rename(address, trimmed)
    saved.rename(address, trimmed)
    devices = client.devices()
    needsYou = client.needsYou()
  }

  /** Stops using a Device here; revoking the phone is done on the Device (ADR 0040). */
  fun forget(address: String) {
    if (shown?.address == address) {
      leaveChat()
      leaveGroup()
      shown = null
      screen = null
    }
    client.forget(address)
    saved.remove(address)
    writings.keys.filter { it.address == address }.forEach { writings.remove(it)?.forget() }
    preferences.forgetDrafts(address)
    devices = client.devices()
    workspaces.remove(address)
    needsYou = client.needsYou()
    statuses = statuses.filterKeys { it.address != address }
    router.forget(address)
  }

  fun device(address: String): DeviceView? = devices.firstOrNull { it.address == address }

  /** The Pane a notification names, on a Device paired here. */
  fun ref(pushed: PushedPane): PaneRef? =
    devices.firstOrNull { it.deviceId == pushed.device }?.let { PaneRef(it.address, pushed.pane) }

  /**
   * A notification shows in the foreground only while its Device is not connected here: a connected
   * one's change already raises a banner, and the Pane on screen none.
   */
  fun presents(pushed: PushedPane): Boolean {
    val ref = ref(pushed) ?: return true
    return device(ref.address)?.connected != true && shown != ref
  }

  /** A Pane in the lists, or a Member's of a group chat in them (ADR 0120). */
  fun pane(ref: PaneRef): PaneView? =
    workspaces[ref.address]
      ?.asSequence()
      ?.flatMap { it.everyPane }
      ?.firstOrNull { it.id == ref.pane }

  fun workspace(ref: PaneRef): WorkspaceView? =
    workspaces[ref.address]?.firstOrNull { workspace ->
      workspace.everyPane.any { it.id == ref.pane }
    }

  // Workspaces (ADR 0112)

  /**
   * A Call the library waits on, off the main thread. What it changed is read before this returns,
   * so a new Pane is known by the time its page opens.
   */
  private suspend fun <T> ask(call: CompanionInterface.() -> T): T {
    val answer = withContext(Dispatchers.IO) { client.call() }
    refresh()
    return answer
  }

  suspend fun agentsToStart(address: String): List<AgentChoice> = ask { agentsToStart(address) }

  fun places(address: String): List<Folder> = client.places(address)

  suspend fun browse(address: String, path: String): FolderListing = ask { browse(address, path) }

  suspend fun worktreeOptions(address: String, workspace: ULong): WorktreeOptions = ask {
    worktreeOptions(address, workspace)
  }

  /** Makes the Workspace and returns its Pane, where `agent` starts, in a Chat or a terminal. */
  suspend fun createWorkspace(
    address: String,
    place: NewWorkspace,
    agent: String?,
    chat: Boolean,
  ): PaneRef = PaneRef(address, ask { createWorkspace(address, place, agent, chat) })

  suspend fun createTerminal(address: String, workspace: ULong, agent: String?): PaneRef =
    PaneRef(address, ask { createTerminal(address, workspace, agent) })

  suspend fun createChat(address: String, workspace: ULong, agent: String): PaneRef =
    PaneRef(address, ask { createChat(address, workspace, agent) })

  suspend fun teams(address: String): List<TeamChoice> = ask { teams(address) }

  suspend fun startGroup(address: String, workspace: ULong, team: String): PaneRef =
    PaneRef(address, ask { startGroup(address, workspace, team) })

  /** What the Agents' CLIs have recorded, in `workspace`'s folder or on the whole Device. */
  suspend fun pastConversations(
    address: String,
    workspace: ULong?,
    search: String,
    after: String?,
  ): PastConversations = ask { pastConversations(address, workspace, search, after) }

  suspend fun openConversation(
    address: String,
    conversation: PastConversation,
    workspace: ULong,
    inTerminal: Boolean,
    here: Boolean,
  ): PaneRef =
    PaneRef(address, ask { openConversation(address, conversation, workspace, inTerminal, here) })

  /**
   * Moves the Pane's conversation into a Chat or into a terminal; returns once it is there, or was
   * given up here.
   */
  suspend fun handOver(ref: PaneRef, toChat: Boolean, endOthers: Boolean) {
    givenUp.remove(ref)
    try {
      ask { handOver(ref.address, ref.pane, toChat, endOthers) }
    } catch (failure: MobileException.Interrupted) {
      if (!givenUp.remove(ref)) throw failure
    }
  }

  fun cancelHandover(ref: PaneRef) {
    givenUp.add(ref)
    client.cancelHandover(ref.address, ref.pane)
    refresh()
  }

  suspend fun worktreeRemoval(address: String, workspace: ULong): WorktreeRemoval = ask {
    worktreeRemoval(address, workspace)
  }

  suspend fun removeWorktree(
    address: String,
    workspace: ULong,
    shown: WorktreeRemoval,
    deleteBranch: Boolean,
    skipTeardown: Boolean,
  ) = ask { removeWorktree(address, workspace, shown, deleteBranch, skipTeardown) }

  fun renameWorkspace(address: String, workspace: ULong, name: String) {
    client.renameWorkspace(address, workspace, name)
    refresh()
  }

  fun pinWorkspace(address: String, workspace: ULong, pinned: Boolean) {
    client.pinWorkspace(address, workspace, pinned)
    refresh()
  }

  /**
   * Moves the Workspace here at once, so a dropped row stays where it was dropped until the
   * Server's own order comes.
   */
  fun moveWorkspace(address: String, workspace: ULong, index: Int) {
    val list = workspaces[address]?.toMutableList() ?: return
    val from = list.indexOfFirst { it.id == workspace }
    if (from < 0 || from == index) return
    list.add(index, list.removeAt(from))
    workspaces[address] = list
    client.moveWorkspace(address, workspace, index.toUInt())
    refresh()
  }

  fun closeWorkspace(address: String, workspace: ULong) {
    client.closeWorkspace(address, workspace)
    refresh()
  }

  fun closeTerminal(ref: PaneRef) {
    client.closeTerminal(ref.address, ref.pane)
    refresh()
  }

  // Agents

  /** Every Agent on every connected Device, in Device and Workspace order. */
  val agents: List<AgentItem>
    get() = devices.filter { it.connected }.flatMap(::agents)

  fun agents(vararg statuses: AgentStatus): List<AgentItem> = agents.filter {
    it.agent.status in statuses
  }

  /** A Device's Agents, whatever its connection. */
  fun agents(device: DeviceView): List<AgentItem> =
    (workspaces[device.address] ?: emptyList()).flatMap { workspace ->
      workspace.panes.mapNotNull { pane ->
        pane.agent?.let { agent ->
          AgentItem(PaneRef(device.address, pane.id), device.label, workspace.name, pane, agent)
        }
      }
    }

  // The Pane on screen (ADR 0041)

  /**
   * The Pane now on screen, at the grid its font and visible area give: the phone reports focus and
   * sizes the terminal like a window. Opening it marks it seen.
   */
  fun show(ref: PaneRef, rows: UShort, columns: UShort, cellWidth: UShort, cellHeight: UShort) {
    if (shown != ref) {
      shown = ref
      screen = client.terminal(ref.address, ref.pane)
      alerts.dismissBanner(ref)
    }
    client.showPane(ref.address, ref.pane, rows, columns, cellWidth, cellHeight)
  }

  /**
   * The Pane now on screen is a Chat or a group chat, which stays open under its own pages and
   * through a rotation (ADR 0115), a group chat under its Members' Chats too (ADR 0120).
   */
  fun showChat(ref: PaneRef) {
    // A terminal shown till now gives its focus and size back.
    shown?.takeIf { it != ref }?.let(::hide)
    shown = ref
    alerts.dismissBanner(ref)
    if (chat?.ref != ref) leaveChat()
    val pane = pane(ref)
    if (group?.ref != ref && group?.ref != pane?.memberOf?.let { PaneRef(ref.address, it) })
      leaveGroup()
    if (chat?.ref == ref || group?.ref == ref) return
    chatProblem = null
    try {
      val writing =
        writings.getOrPut(ref) {
          Writing(preferences.draft(ref)) { preferences.keepDraft(ref, it) }
        }
      if (pane?.group == true)
        group = OpenGroup(ref, client.openGroup(ref.address, ref.pane), writing, alerts::report)
      else chat = OpenChat(ref, client.openChat(ref.address, ref.pane), writing, alerts::report)
    } catch (_: MobileException.ChatsUnsupported) {
      chatProblem = ChatEnded.Unsupported
    } catch (failure: MobileException) {
      chatProblem = ChatEnded.Failed(failure.message.orEmpty())
    }
  }

  fun leaveChat(ref: PaneRef) {
    if (chat?.ref == ref) leaveChat()
    // Under a Member's Chat it is still open, and not under a terminal.
    val top = router.path.lastOrNull()?.pane
    if (group?.ref.let { it != top && it?.pane != top?.let(::pane)?.memberOf }) leaveGroup()
    if (shown == ref) shown = null
  }

  /** What is open in `ref`, a Chat or a group chat. */
  fun room(ref: PaneRef): OpenRoom? =
    chat?.takeIf { it.ref == ref } ?: group?.takeIf { it.ref == ref }

  /** Once more, after the computer stopped showing it. */
  fun openAgain(ref: PaneRef) {
    if (chat?.ref == ref) leaveChat()
    if (group?.ref == ref) leaveGroup()
    showChat(ref)
  }

  private fun leaveChat() {
    chat?.leave()
    chat = null
  }

  private fun leaveGroup() {
    group?.leave()
    group = null
  }

  /** A terminal image's PNG once the library fetched it (ADR 0065). */
  fun terminalImage(key: String): ByteArray? = client.terminalImage(key)

  /** The Pane left the screen or the app went inactive: focus and sizing go back. */
  fun hide(ref: PaneRef) {
    if (shown != ref) return
    client.showPane(null, ref.pane, 0u, 0u, 0u, 0u)
    shown = null
    screen = null
  }

  fun send(text: String) {
    val shown = shown ?: return
    client.sendText(shown.address, shown.pane, text)
  }

  /** A key from the row above the keyboard, with its sticky Ctrl (ADR 0041). */
  fun send(key: Key, control: Boolean = false) {
    val shown = shown ?: return
    client.sendKey(shown.address, shown.pane, key, control)
  }

  /** Pasted text, which the Server brackets when the program asked (ADR 0041). */
  fun paste(text: String) {
    val shown = shown ?: return
    client.paste(shown.address, shown.pane, text)
  }

  /** The field's draft: a paste, then Return once the program has taken it (ADR 0041). */
  fun submit(text: String) {
    val shown = shown ?: return
    client.submit(shown.address, shown.pane, text)
  }

  /** A swipe of `lines` over a cell, positive towards what came before: wheel motion. */
  fun wheel(row: UShort, column: UShort, lines: Int) {
    val shown = shown ?: return
    client.wheel(shown.address, shown.pane, row, column, lines)
  }

  /** A tap where the program tracks the mouse: a click on the cell (ADR 0041). */
  fun click(row: UShort, column: UShort) {
    val shown = shown ?: return
    client.click(shown.address, shown.pane, row, column)
  }

  // The Pane's selection, the one every viewer shares (ADR 0008)

  fun selectWord(row: UShort, column: UShort) {
    val shown = shown ?: return
    client.selectWord(shown.address, shown.pane, row, column)
    refresh()
  }

  fun selectRange(fromRow: UShort, fromColumn: UShort, toRow: UShort, toColumn: UShort) {
    val shown = shown ?: return
    client.selectRange(shown.address, shown.pane, fromRow, fromColumn, toRow, toColumn)
    refresh()
  }

  fun clearSelection() {
    val shown = shown ?: return
    client.clearSelection(shown.address, shown.pane)
    refresh()
  }

  /** Copies the selection; its text comes back as an event, onto the clipboard. */
  fun copySelection() {
    val shown = shown ?: return
    client.copySelection(shown.address, shown.pane)
    refresh()
  }

  fun scrollToBottom() {
    val shown = shown ?: return
    client.scrollToBottom(shown.address, shown.pane)
  }
}

/**
 * Wakes the Session on the main thread when the library reports a change. The library calls
 * `changed` from its own thread, once until `takeChanges` ran (ADR 0039). It is handed to the
 * library before the Session exists, so the Session binds itself after.
 */
class SessionListener : Listener {
  private val main = Handler(Looper.getMainLooper())
  @Volatile private var handler: (() -> Unit)? = null

  fun bind(handler: () -> Unit) {
    this.handler = handler
  }

  override fun changed() {
    main.post { handler?.invoke() }
  }
}
