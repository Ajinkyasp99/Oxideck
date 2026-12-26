package dev.oxideck.app

import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import dev.oxideck.app.files.Transfer
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test

class TransfersTest {
    private val transfers = InstrumentationRegistry.getInstrumentation().targetContext.app.transfers

    @Test
    fun aSharedFileThatIsGoneFailsWithAMessage() =
        failsToOpen("content://media/external/images/media/999999999")

    @Test
    fun aSharedFileThisAppMayNotReadFailsWithAMessage() = failsToOpen("content://com.android.contacts/contacts/1")

    private fun failsToOpen(uri: String) = runBlocking {
        val known = transfers.list.value.map { it.id }

        withTimeout(10_000) { transfers.uploadToShelf(Uri.parse(uri)).join() }

        val added = transfers.list.value.single { it.id !in known }
        assertEquals(Transfer.State.Failed("this file can't be opened"), added.state)
    }
}
