package dev.oxideck.app

import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import androidx.test.platform.app.InstrumentationRegistry
import dev.oxideck.app.link.DeviceKey
import dev.oxideck.app.link.SERVICE_TYPE
import dev.oxideck.app.link.findLaptop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECPoint
import java.security.spec.ECPublicKeySpec
import java.util.Base64

class LinkTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun theDeviceKeySignsTextTheHubCanCheck() {
        val point = Base64.getDecoder().decode(DeviceKey.publicKey())
        assertEquals(65, point.size)
        assertEquals(4, point[0].toInt())
        val curve = (KeyPairGenerator.getInstance("EC").apply { initialize(256) }.generateKeyPair().public as ECPublicKey)
            .params
        val key = KeyFactory.getInstance("EC").generatePublic(
            ECPublicKeySpec(
                ECPoint(BigInteger(1, point.copyOfRange(1, 33)), BigInteger(1, point.copyOfRange(33, 65))),
                curve,
            ),
        )

        val signature = Base64.getDecoder().decode(DeviceKey.sign("hello"))

        val check = Signature.getInstance("SHA256withECDSA").apply { initVerify(key) }
        assertTrue(check.apply { update("hello".toByteArray()) }.verify(signature))
    }

    /** Two laptops announce themselves. Only the paired one may be found. */
    @Test
    fun findsThePairedLaptopOnTheNetwork() = runBlocking {
        val wanted = "ab".repeat(32)
        val manager = context.getSystemService(NsdManager::class.java)
        val announced = listOf("cd".repeat(32) to 1111, wanted to 2222).map { (hub, port) ->
            val service = NsdServiceInfo().apply {
                serviceName = "OxiDeck ${hub.take(16)}"
                serviceType = SERVICE_TYPE
                this.port = port
                setAttribute("hub", hub)
            }
            Announced().also { manager.registerService(service, NsdManager.PROTOCOL_DNS_SD, it) }
        }
        try {
            val address = withTimeout(20_000) { findLaptop(context, wanted).first() }

            assertEquals(2222, address.port)
            assertNotEquals("", address.host)
        } finally {
            announced.forEach(manager::unregisterService)
        }
    }

    private class Announced : NsdManager.RegistrationListener {
        override fun onServiceRegistered(service: NsdServiceInfo) = Unit
        override fun onServiceUnregistered(service: NsdServiceInfo) = Unit
        override fun onRegistrationFailed(service: NsdServiceInfo, errorCode: Int) = Unit
        override fun onUnregistrationFailed(service: NsdServiceInfo, errorCode: Int) = Unit
    }
}
