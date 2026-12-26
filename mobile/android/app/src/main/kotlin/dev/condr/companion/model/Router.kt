package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.navigation3.runtime.NavKey
import kotlinx.serialization.Serializable

enum class AppTab {
  AGENTS,
  DEVICES,
  SETTINGS,
}

sealed interface DeviceRoute : NavKey {
  @Serializable data class Device(val address: String) : DeviceRoute

  @Serializable data class Pane(val ref: PaneRef) : DeviceRoute

  /** A row of the Chat in `ref`, its whole text to select from (ADR 0115). */
  @Serializable data class ChatText(val ref: PaneRef, val row: String) : DeviceRoute

  /** What a Turn of the Chat in `ref` changed in one file. */
  @Serializable
  data class ChatFile(val ref: PaneRef, val turn: String, val path: String) : DeviceRoute

  /** New Workspace, or New Worktree of the Workspace `repository` (ADR 0112). */
  @Serializable
  data class NewWorkspace(val address: String, val repository: ULong? = null) : DeviceRoute

  @Serializable data class RemoveWorktree(val address: String, val workspace: ULong) : DeviceRoute
}

/** The Pane whose page this is, or whose Chat's. */
val DeviceRoute.pane: PaneRef?
  get() =
    when (this) {
      is DeviceRoute.Pane -> ref
      is DeviceRoute.ChatText -> ref
      is DeviceRoute.ChatFile -> ref
      else -> null
    }

sealed interface SettingsRoute : NavKey {
  @Serializable data object PhoneName : SettingsRoute

  @Serializable data object LostPhone : SettingsRoute
}

/**
 * Where the app is: the tab and each tab's stack. Opening a Pane from a banner or the score lands
 * on the Agents tab, and forgetting a Device drops every route into it. The stacks live here, in
 * the process, so a recreated Activity finds them where it left them.
 */
class Router {
  var tab by mutableStateOf(AppTab.AGENTS)
  val agentsPath = mutableStateListOf<DeviceRoute>()
  val devicesPath = mutableStateListOf<DeviceRoute>()
  val settingsPath = mutableStateListOf<SettingsRoute>()
  var pairingAnother by mutableStateOf(false)

  /**
   * The first screen is showing, which shows a change itself: a banner there is felt, not shown.
   */
  val showsHome: Boolean
    get() = tab == AppTab.AGENTS && agentsPath.isEmpty()

  /** Opens a Pane from anywhere: a banner, the score. */
  fun open(ref: PaneRef) {
    tab = AppTab.AGENTS
    agentsPath.clear()
    agentsPath.add(DeviceRoute.Pane(ref))
  }

  /**
   * Opens a Pane from a notification, over its Device's Workspace list, where the app stays if the
   * Pane is gone (ADR 0047).
   */
  fun openNotified(ref: PaneRef) {
    tab = AppTab.AGENTS
    agentsPath.clear()
    agentsPath.add(DeviceRoute.Device(ref.address))
    agentsPath.add(DeviceRoute.Pane(ref))
  }

  /** The stack on screen, of the two that open Devices. */
  val path: MutableList<DeviceRoute>
    get() = if (tab == AppTab.AGENTS) agentsPath else devicesPath

  /** The Pane is gone: its pages leave whichever stack shows them. */
  fun close(ref: PaneRef) {
    agentsPath.removeAll { it.pane == ref }
    devicesPath.removeAll { it.pane == ref }
  }

  fun forget(address: String) {
    val leaves = { route: DeviceRoute ->
      when (route) {
        is DeviceRoute.Device -> route.address == address
        is DeviceRoute.Pane -> route.ref.address == address
        is DeviceRoute.ChatText -> route.ref.address == address
        is DeviceRoute.ChatFile -> route.ref.address == address
        is DeviceRoute.NewWorkspace -> route.address == address
        is DeviceRoute.RemoveWorktree -> route.address == address
      }
    }
    agentsPath.removeAll(leaves)
    devicesPath.removeAll(leaves)
  }
}
