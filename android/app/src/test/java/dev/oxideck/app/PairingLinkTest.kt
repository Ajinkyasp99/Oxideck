package dev.oxideck.app

import dev.oxideck.app.link.PairingLink
import dev.oxideck.app.link.SavedLaptop
import dev.oxideck.app.link.to32Bytes
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.math.BigInteger

class PairingLinkTest {
    private val hub = "ab".repeat(32)

    @Test
    fun readsTheLinkFromTheLaptop() {
        val link = PairingLink.parse("oxideck://pair?host=192.168.1.5,10.0.0.2&port=47810&hub=$hub&code=c0de")

        assertEquals(PairingLink(listOf("192.168.1.5", "10.0.0.2"), 47810, hub, "c0de"), link)
    }

    @Test
    fun refusesOtherCodes() {
        for (text in listOf(
            "",
            "https://example.com",
            "oxideck://other?host=a&port=1&hub=$hub&code=x",
            "oxideck://pair?host=a&port=0&hub=$hub&code=x",
            "oxideck://pair?host=a&port=1&hub=short&code=x",
            "oxideck://pair?host=a&port=1&hub=$hub",
            "not a link %%%",
        )) {
            assertNull(text, PairingLink.parse(text))
        }
    }

    @Test
    fun theWorkingAddressMovesToTheFront() {
        val laptop = SavedLaptop("laptop", hub, "id", listOf("a", "b"), 1)

        assertEquals(listOf("b", "a"), laptop.withWorkingAddress("b", 1).hosts)
        assertEquals(listOf("c", "a", "b"), laptop.withWorkingAddress("c", 2).hosts)
        assertEquals(2, laptop.withWorkingAddress("c", 2).port)
    }

    @Test
    fun keyNumbersAreAlways32Bytes() {
        assertArrayEquals(ByteArray(31) + byteArrayOf(5), BigInteger.valueOf(5).to32Bytes())
        val large = ByteArray(32) { -1 }
        assertArrayEquals(large, BigInteger(1, large).to32Bytes())
    }
}
