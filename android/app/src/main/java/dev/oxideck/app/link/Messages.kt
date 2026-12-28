package dev.oxideck.app.link

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** The messages described in docs/protocol.md. */
val HubJson = Json {
    // A newer hub may add fields.
    ignoreUnknownKeys = true
    encodeDefaults = true
}

@Serializable
sealed interface ToHub {
    @Serializable
    @SerialName("pair")
    data class Pair(
        val code: String,
        val name: String,
        val kind: DeviceKind,
        @SerialName("public_key") val publicKey: String,
        val signature: String,
    ) : ToHub

    @Serializable
    @SerialName("auth")
    data class Auth(@SerialName("device_id") val deviceId: String, val signature: String) : ToHub

    @Serializable
    @SerialName("get_status")
    data object GetStatus : ToHub

    @Serializable
    @SerialName("list_files")
    data class ListFiles(val path: String) : ToHub

    @Serializable
    @SerialName("start_screen")
    data class StartScreen(val quality: Quality, val monitor: String?) : ToHub

    @Serializable
    @SerialName("set_quality")
    data class SetQuality(val quality: Quality) : ToHub

    /** Shows one of the laptop's monitors, or all of them. */
    @Serializable
    @SerialName("set_monitor")
    data class SetMonitor(val monitor: String?) : ToHub

    @Serializable
    @SerialName("shown")
    data object Shown : ToHub

    @Serializable
    @SerialName("move_to")
    data class MoveTo(val x: Float, val y: Float) : ToHub

    @Serializable
    @SerialName("button")
    data class Button(val button: MouseButton, val down: Boolean) : ToHub

    @Serializable
    @SerialName("scroll")
    data class Scroll(val x: Int, val y: Int) : ToHub

    @Serializable
    @SerialName("text")
    data class Text(val text: String) : ToHub

    @Serializable
    @SerialName("keys")
    data class Keys(val keys: List<String>) : ToHub

    @Serializable
    @SerialName("download")
    data class Download(val path: String) : ToHub

    @Serializable
    @SerialName("upload")
    data class Upload(
        val folder: String,
        val name: String,
        val size: Long,
        val replace: Boolean,
    ) : ToHub

    @Serializable
    @SerialName("follow")
    data object Follow : ToHub

    @Serializable
    @SerialName("decide")
    data class Decide(val approval: String, val allow: Boolean) : ToHub

    @Serializable
    @SerialName("open_session")
    data class OpenSession(val id: String) : ToHub

    @Serializable
    @SerialName("open_oxishell")
    data object OpenOxishell : ToHub

    @Serializable
    @SerialName("new_tab")
    data class NewTab(val project: Long) : ToHub

    @Serializable
    @SerialName("open_pane")
    data class OpenPane(val id: Long) : ToHub

    @Serializable
    @SerialName("reply")
    data class Reply(val text: String) : ToHub

    @Serializable
    @SerialName("press")
    data class Press(val key: String) : ToHub

    @Serializable
    @SerialName("shelf_add_text")
    data class ShelfAddText(val text: String) : ToHub

    @Serializable
    @SerialName("shelf_add")
    data class ShelfAdd(val name: String, val size: Long) : ToHub

    @Serializable
    @SerialName("shelf_get")
    data class ShelfGet(val id: String) : ToHub

    @Serializable
    @SerialName("shelf_delete")
    data class ShelfDelete(val id: String) : ToHub

    @Serializable
    @SerialName("shelf_clear")
    data object ShelfClear : ToHub

    @Serializable
    @SerialName("shelf_to_session")
    data class ShelfToSession(val id: String, val session: String, val message: String) : ToHub
}

@Serializable
enum class DeviceKind {
    @SerialName("phone")
    Phone,

    @SerialName("tablet")
    Tablet,
}

@Serializable
enum class Quality {
    @SerialName("low")
    Low,

    @SerialName("medium")
    Medium,

    @SerialName("high")
    High,
}

@Serializable
enum class MouseButton {
    @SerialName("left")
    Left,

    @SerialName("right")
    Right,
}

@Serializable
sealed interface FromHub {
    @Serializable
    @SerialName("hello")
    data class Hello(@SerialName("hub_id") val hubId: String, val nonce: String) : FromHub

    @Serializable
    @SerialName("welcome")
    data class Welcome(@SerialName("device_id") val deviceId: String, val laptop: String) : FromHub

    @Serializable
    @SerialName("denied")
    data class Denied(val reason: DenyReason) : FromHub

    @Serializable
    @SerialName("status")
    data class Status(val name: String, val battery: Battery? = null) : FromHub

    @Serializable
    @SerialName("files")
    data class Files(val path: String, val files: List<FileInfo>) : FromHub

    @Serializable
    @SerialName("screen_started")
    data class ScreenStarted(
        val width: Int,
        val height: Int,
        /** The monitor in the picture, or null for all of them. */
        val monitor: String? = null,
        /** From left to right. An older hub doesn't send them. */
        val monitors: List<Monitor> = emptyList(),
    ) : FromHub

    /** Whether a tap ended up in something that can be typed into. */
    @Serializable
    @SerialName("text_field")
    data class TextField(val focused: Boolean) : FromHub

    @Serializable
    @SerialName("screen_ended")
    data class ScreenEnded(val reason: ScreenEnd) : FromHub

    @Serializable
    @SerialName("download_started")
    data class DownloadStarted(val name: String, val size: Long) : FromHub

    @Serializable
    @SerialName("download_finished")
    data class DownloadFinished(val sha256: String) : FromHub

    @Serializable
    @SerialName("upload_ready")
    data object UploadReady : FromHub

    @Serializable
    @SerialName("file_exists")
    data object FileExists : FromHub

    @Serializable
    @SerialName("uploaded")
    data class Uploaded(val path: String, val sha256: String) : FromHub

    @Serializable
    @SerialName("done")
    data object Done : FromHub

    /** Sent by itself after every change, like [Sessions] and [Shelf]. */
    @Serializable
    @SerialName("tasks")
    data class Tasks(val tasks: List<Task>) : FromHub

    @Serializable
    @SerialName("sessions")
    data class Sessions(val sessions: List<Session>) : FromHub

    @Serializable
    @SerialName("shelf")
    data class Shelf(val items: List<ShelfItem>) : FromHub

    @Serializable
    @SerialName("shelf_added")
    data class ShelfAdded(val id: String, val sha256: String) : FromHub

    @Serializable
    @SerialName("session_text")
    data class SessionText(val text: String) : FromHub

    @Serializable
    @SerialName("session_ended")
    data object SessionEnded : FromHub

    @Serializable
    @SerialName("oxishell")
    data class Oxishell(val running: Boolean, val projects: List<Project>) : FromHub

    @Serializable
    @SerialName("tab_opened")
    data class TabOpened(val pane: Long) : FromHub

    @Serializable
    @SerialName("pane_opened")
    data class PaneOpened(@SerialName("can_type") val canType: Boolean) : FromHub

    @Serializable
    @SerialName("error")
    data class Error(val message: String) : FromHub
}

@Serializable
enum class Agent(val label: String) {
    @SerialName("claude")
    Claude("Claude"),

    @SerialName("codex")
    Codex("Codex"),
}

@Serializable
enum class TaskState {
    @SerialName("running")
    Running,

    @SerialName("waiting")
    Waiting,

    @SerialName("done")
    Done,

    @SerialName("failed")
    Failed,

    @SerialName("stopped")
    Stopped,
}

/** What an agent on the laptop is doing. */
@Serializable
data class Task(
    val id: String,
    val agent: Agent,
    val folder: String,
    val title: String,
    val state: TaskState,
    val detail: String,
    val updated: Long,
    val approvals: List<Approval> = emptyList(),
    val session: String? = null,
    val pane: Long? = null,
)

/** Something the agent may only do if the user allows it. */
@Serializable
data class Approval(val id: String, val tool: String, val request: String, val folder: String)

/** One of OxiShell's workspaces. */
@Serializable
data class Project(val id: Long, val name: String, val branch: String? = null, val unread: Int, val tabs: List<Tab>)

@Serializable
data class Tab(val id: Long, val name: String, val panes: List<Pane>)

/** One terminal. A tab has several when it is split. */
@Serializable
data class Pane(
    val id: Long,
    val title: String,
    val agent: String? = null,
    val state: PaneState? = null,
    val ports: List<Int> = emptyList(),
)

@Serializable
enum class PaneState {
    @SerialName("running") Running,
    @SerialName("waiting") Waiting,
    @SerialName("idle") Idle,
}

/** An agent started with `deck`. */
@Serializable
data class Session(val id: String, val program: String, val folder: String)

@Serializable
data class ShelfItem(
    val id: String,
    val kind: ItemKind,
    val name: String,
    val from: String,
    val size: Long,
    val time: Long,
    /** The start of a text. */
    val text: String? = null,
)

@Serializable
enum class ItemKind {
    @SerialName("text")
    Text,

    @SerialName("image")
    Image,

    @SerialName("file")
    File,
}

@Serializable
data class Monitor(val name: String)

@Serializable
data class Battery(val percent: Int, val charging: Boolean)

@Serializable
data class FileInfo(val name: String, val folder: Boolean, val size: Long, val modified: Long)

@Serializable
enum class DenyReason {
    @SerialName("bad_code")
    BadCode,

    @SerialName("unknown_device")
    UnknownDevice,

    @SerialName("bad_signature")
    BadSignature,
}

@Serializable
enum class ScreenEnd {
    @SerialName("disconnected_on_laptop")
    DisconnectedOnLaptop,

    @SerialName("capture_failed")
    CaptureFailed,
}
