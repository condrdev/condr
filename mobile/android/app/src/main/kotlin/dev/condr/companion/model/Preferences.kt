package dev.condr.companion.model

import android.content.Context
import android.provider.Settings
import androidx.compose.runtime.mutableStateOf
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences as Prefs
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.floatPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json

private val PaneRef.key: String
  get() = "$address#$pane"

private val Context.preferencesStore: DataStore<Prefs> by preferencesDataStore("preferences")

/**
 * What the person set and the app keeps: the terminal's text size, this phone's name, the Agent a
 * new terminal starts, the drafts of its Chats and whether the lock is on. Read once at launch,
 * written through as they change.
 */
class Preferences private constructor(private val store: DataStore<Prefs>, initial: Prefs) {
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

  private val fontSizeState = mutableStateOf(initial[FONT_SIZE] ?: DEFAULT_FONT)
  private val phoneNameState = mutableStateOf(initial[PHONE_NAME] ?: "")
  private val namedState = mutableStateOf(initial[PHONE_NAME] != null)
  private val lockOnState = mutableStateOf(initial[LOCK_ON] ?: false)
  private val pushOnState = mutableStateOf(initial[PUSH_ON] ?: false)
  private val lastAgentState = mutableStateOf(initial[LAST_AGENT])
  private val opensChatState = mutableStateOf(initial[OPENS_CHAT] ?: true)
  private val steersState = mutableStateOf(initial[STEERS] ?: true)
  /** By Pane, the last written last. */
  private val drafts: LinkedHashMap<String, Draft> =
    initial[DRAFTS]
      ?.let { runCatching { Json.decodeFromString<LinkedHashMap<String, Draft>>(it) } }
      ?.getOrNull() ?: LinkedHashMap()
  private var keeping: Job? = null
  private var pushRegisteredValue = initial[PUSH_REGISTERED] ?: false
  private var pushAskedValue = initial[PUSH_ASKED] ?: false

  var fontSize: Float
    get() = fontSizeState.value
    set(value) {
      fontSizeState.value = value.coerceIn(SMALLEST_FONT, LARGEST_FONT)
      write { it[FONT_SIZE] = fontSizeState.value }
    }

  /** The name the phone pairs under; a Server lists it by it (ADR 0040). */
  var phoneName: String
    get() = phoneNameState.value
    set(value) {
      phoneNameState.value = value
      namedState.value = true
      write { it[PHONE_NAME] = value }
    }

  /** Whether the phone has a name of its own yet: only the first pairing asks for one. */
  val named: Boolean
    get() = namedState.value

  /**
   * The Agent last started from here, by kind id; empty for a terminal alone, and null before the
   * first.
   */
  var lastAgent: String?
    get() = lastAgentState.value
    set(value) {
      lastAgentState.value = value
      if (value != null) write { it[LAST_AGENT] = value }
    }

  /** Whether a new Agent opens as a Chat: at first, then as it was last chosen (ADR 0115). */
  var opensChat: Boolean
    get() = opensChatState.value
    set(value) {
      opensChatState.value = value
      write { it[OPENS_CHAT] = value }
    }

  /** Whether Send steers while a Chat's Agent works, rather than queue (ADR 0115). */
  var steers: Boolean
    get() = steersState.value
    set(value) {
      steersState.value = value
      write { it[STEERS] = value }
    }

  /** What was left unsent in a Chat (ADR 0115). */
  fun draft(ref: PaneRef): Draft = drafts[ref.key] ?: Draft()

  fun keepDraft(ref: PaneRef, draft: Draft) {
    drafts.remove(ref.key)
    if (!draft.isEmpty) drafts[ref.key] = draft
    // A closed Pane's draft is not told apart from another's; the oldest make room.
    while (drafts.size > MOST_DRAFTS) drafts.remove(drafts.keys.first())
    writeDrafts()
  }

  /** Those of a Device no longer paired here. */
  fun forgetDrafts(address: String) {
    if (drafts.keys.removeAll { it.substringBeforeLast('#') == address }) writeDrafts()
  }

  private fun writeDrafts() {
    val kept = LinkedHashMap(drafts)
    // One write once the typing pauses, so an older draft never lands on a newer one.
    keeping?.cancel()
    keeping = scope.launch {
      delay(300)
      store.edit { it[DRAFTS] = Json.encodeToString(kept) }
    }
  }

  /** The lock is off until the owner turns it on (ADR 0048). */
  var lockOn: Boolean
    get() = lockOnState.value
    set(value) {
      lockOnState.value = value
      write { it[LOCK_ON] = value }
    }

  /** What every `Hello` says about pushes, as the last registration left it (ADR 0047). */
  var pushOn: Boolean
    get() = pushOnState.value
    set(value) {
      pushOnState.value = value
      write { it[PUSH_ON] = value }
    }

  /** Whether Condr Cloud may hold a registration to remove. */
  var pushRegistered: Boolean
    get() = pushRegisteredValue
    set(value) {
      pushRegisteredValue = value
      write { it[PUSH_REGISTERED] = value }
    }

  /**
   * Whether the system's notification prompt was shown: like iOS's, it is asked once, and Android
   * shows it twice at most.
   */
  var pushAsked: Boolean
    get() = pushAskedValue
    set(value) {
      pushAskedValue = value
      write { it[PUSH_ASKED] = value }
    }

  private fun write(edit: (androidx.datastore.preferences.core.MutablePreferences) -> Unit) {
    scope.launch { store.edit(edit) }
  }

  companion object {
    const val SMALLEST_FONT = 8f
    const val LARGEST_FONT = 20f
    const val DEFAULT_FONT = 12.5f
    private val FONT_SIZE = floatPreferencesKey("terminal.fontSize")
    private val PHONE_NAME = stringPreferencesKey("phone.name")
    private val LAST_AGENT = stringPreferencesKey("agent.last")
    private val OPENS_CHAT = booleanPreferencesKey("agent.opensChat")
    private val STEERS = booleanPreferencesKey("chat.steers")
    private val DRAFTS = stringPreferencesKey("chat.drafts")
    private const val MOST_DRAFTS = 50
    private val LOCK_ON = booleanPreferencesKey("lock.on")
    private val PUSH_ON = booleanPreferencesKey("push.on")
    private val PUSH_REGISTERED = booleanPreferencesKey("push.registered")
    private val PUSH_ASKED = booleanPreferencesKey("push.asked")

    /** The app's preferences, read now: a few bytes, before anything is drawn. */
    fun load(context: Context): Preferences {
      val store = context.preferencesStore
      return Preferences(store, runBlocking { store.data.first() })
    }

    /** Preferences that forget between launches: a demo scene's. */
    fun ephemeral(context: Context): Preferences {
      // Its own file each time: DataStore refuses two instances over one file, and a demo
      // scene may follow another in the same process.
      val file = context.cacheDir.resolve("demo-${java.util.UUID.randomUUID()}.preferences_pb")
      val store = androidx.datastore.preferences.core.PreferenceDataStoreFactory.create { file }
      return Preferences(store, androidx.datastore.preferences.core.emptyPreferences())
    }

    /** Preferences over a store that never touches a file, for tests. */
    fun inMemory(): Preferences {
      val store =
        object : DataStore<Prefs> {
          private val state =
            kotlinx.coroutines.flow.MutableStateFlow(
              androidx.datastore.preferences.core.emptyPreferences(),
            )
          override val data: kotlinx.coroutines.flow.Flow<Prefs> = state

          override suspend fun updateData(transform: suspend (t: Prefs) -> Prefs): Prefs {
            val next = transform(state.value)
            state.value = next
            return next
          }
        }
      return Preferences(store, androidx.datastore.preferences.core.emptyPreferences())
    }

    /** The name the person gave this phone in its settings, to offer at pairing. */
    fun systemDeviceName(context: Context): String =
      Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.takeIf {
        it.isNotBlank()
      } ?: "Android"
  }
}
