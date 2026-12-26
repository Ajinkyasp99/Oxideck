package dev.oxideck.app.link

import android.content.Context
import androidx.core.content.edit
import kotlinx.serialization.Serializable

/** The laptop this device is paired with. */
@Serializable
data class SavedLaptop(
    val name: String,
    val hubId: String,
    val deviceId: String,
    /** The address that worked last comes first. */
    val hosts: List<String>,
    val port: Int,
) {
    fun withWorkingAddress(host: String, port: Int) =
        copy(hosts = (listOf(host) + hosts).distinct().take(MAX_HOSTS), port = port)
}

private const val MAX_HOSTS = 4

class LaptopStore(context: Context) {
    private val preferences = context.getSharedPreferences("laptop", Context.MODE_PRIVATE)

    fun load(): SavedLaptop? = preferences.getString(KEY, null)?.let {
        runCatching { HubJson.decodeFromString(SavedLaptop.serializer(), it) }.getOrNull()
    }

    fun save(laptop: SavedLaptop?) = preferences.edit {
        if (laptop == null) {
            remove(KEY)
        } else {
            putString(KEY, HubJson.encodeToString(SavedLaptop.serializer(), laptop))
        }
    }

    private companion object {
        const val KEY = "saved"
    }
}
