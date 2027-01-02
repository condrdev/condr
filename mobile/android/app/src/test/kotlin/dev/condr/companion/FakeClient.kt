package dev.condr.companion

import uniffi.condr_mobile.AgentChoice
import uniffi.condr_mobile.Change
import uniffi.condr_mobile.Chat
import uniffi.condr_mobile.CompanionInterface
import uniffi.condr_mobile.DeviceView
import uniffi.condr_mobile.Event
import uniffi.condr_mobile.Folder
import uniffi.condr_mobile.FolderListing
import uniffi.condr_mobile.Group
import uniffi.condr_mobile.Key
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.NeedsYouItem
import uniffi.condr_mobile.NewWorkspace
import uniffi.condr_mobile.PastConversation
import uniffi.condr_mobile.PastConversations
import uniffi.condr_mobile.SavedDevice
import uniffi.condr_mobile.TeamChoice
import uniffi.condr_mobile.TerminalScreen
import uniffi.condr_mobile.WorkspaceView
import uniffi.condr_mobile.WorktreeOptions
import uniffi.condr_mobile.WorktreeRemoval

/** The library's shape with nothing behind it, for tests of what the app does around it. */
open class FakeClient(private val onPush: (Boolean) -> Unit = {}) : CompanionInterface {
  override fun clearSelection(address: String, pane: ULong) {}

  override fun click(address: String, pane: ULong, row: UShort, column: UShort) {}

  override fun shutdown() {}

  override fun cloudToken(): String = "token"

  override fun copySelection(address: String, pane: ULong) {}

  override fun devices(): List<DeviceView> = emptyList()

  override fun forget(address: String) {}

  override fun needsYou(): List<NeedsYouItem> = emptyList()

  override fun networkChanged() {}

  override fun pair(link: String, label: String?): SavedDevice = SavedDevice(link, label ?: "")

  override fun redeemCode(code: String, address: String?, device: String?): String =
    "p2p://desk.secret"

  override fun paste(address: String, pane: ULong, text: String) {}

  override fun rename(address: String, label: String) {}

  override fun resume() {}

  override fun scrollToBottom(address: String, pane: ULong) {}

  override fun selectRange(
    address: String,
    pane: ULong,
    fromRow: UShort,
    fromColumn: UShort,
    toRow: UShort,
    toColumn: UShort,
  ) {}

  override fun selectWord(address: String, pane: ULong, row: UShort, column: UShort) {}

  override fun sendKey(address: String, pane: ULong, key: Key, control: Boolean) {}

  override fun sendText(address: String, pane: ULong, text: String) {}

  override fun setActive(active: Boolean) {}

  override fun setName(name: String) {}

  override fun setPush(push: Boolean) = onPush(push)

  override fun showPane(
    address: String?,
    pane: ULong,
    rows: UShort,
    columns: UShort,
    cellWidth: UShort,
    cellHeight: UShort,
  ) {}

  override fun terminalImage(key: String): ByteArray? = null

  override fun submit(address: String, pane: ULong, text: String) {}

  override fun suspend() {}

  override fun takeChanges(): List<Change> = emptyList()

  override fun takeEvents(): List<Event> = emptyList()

  override fun terminal(address: String, pane: ULong): TerminalScreen? = null

  override fun wheel(address: String, pane: ULong, row: UShort, column: UShort, lines: Int) {}

  override fun workspaces(address: String): List<WorkspaceView> = emptyList()

  override fun agentsToStart(address: String): List<AgentChoice> = emptyList()

  override fun places(address: String): List<Folder> = emptyList()

  override fun browse(address: String, path: String) =
    FolderListing(path, parent = null, folders = emptyList(), truncated = false)

  override fun worktreeOptions(address: String, workspace: ULong) =
    WorktreeOptions(emptyList(), current = null, setup = null, setupApproved = false)

  override fun worktreeRemoval(address: String, workspace: ULong) =
    WorktreeRemoval("", null, null, emptyList(), 0u, null, teardownApproved = false)

  override fun createWorkspace(
    address: String,
    place: NewWorkspace,
    agent: String?,
    chat: Boolean,
  ): ULong = 1u

  override fun createTerminal(address: String, workspace: ULong, agent: String?): ULong = 1u

  override fun openChat(address: String, pane: ULong): Chat =
    throw MobileException.ChatsUnsupported("none")

  override fun openGroup(address: String, pane: ULong): Group =
    throw MobileException.ChatsUnsupported("none")

  override fun teams(address: String): List<TeamChoice> = emptyList()

  override fun startGroup(address: String, workspace: ULong, team: String): ULong =
    throw MobileException.ChatsUnsupported("none")

  override fun createChat(address: String, workspace: ULong, agent: String): ULong =
    throw MobileException.ChatsUnsupported("none")

  override fun pastConversations(
    address: String,
    workspace: ULong?,
    search: String,
    after: String?,
  ): PastConversations = throw MobileException.ChatsUnsupported("none")

  override fun openConversation(
    address: String,
    conversation: PastConversation,
    workspace: ULong?,
    inTerminal: Boolean,
    here: Boolean,
  ): ULong = throw MobileException.ChatsUnsupported("none")

  override fun handOver(
    address: String,
    pane: ULong,
    toChat: Boolean,
    endOthers: Boolean,
  ): Unit = throw MobileException.ChatsUnsupported("none")

  override fun cancelHandover(address: String, pane: ULong) {}

  override fun removeWorktree(
    address: String,
    workspace: ULong,
    shown: WorktreeRemoval,
    deleteBranch: Boolean,
    skipTeardown: Boolean,
  ) {}

  override fun renameWorkspace(address: String, workspace: ULong, name: String) {}

  override fun pinWorkspace(address: String, workspace: ULong, pinned: Boolean) {}

  override fun moveWorkspace(address: String, workspace: ULong, index: UInt) {}

  override fun closeWorkspace(address: String, workspace: ULong) {}

  override fun closeTerminal(address: String, pane: ULong) {}
}
