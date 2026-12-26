package dev.oxideck.app.link

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import java.net.Inet4Address

data class Address(val host: String, val port: Int)

/** Whether there is a Wi-Fi or cable network. Emits a new value each time the network changes. */
fun localNetwork(context: Context): Flow<Network?> = callbackFlow {
    val manager = context.getSystemService(ConnectivityManager::class.java)
    val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            trySend(network)
        }

        override fun onLost(network: Network) {
            trySend(null)
        }
    }
    val request = NetworkRequest.Builder()
        // The home network counts even without internet.
        .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
        .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
        .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
        .build()
    trySend(null)
    manager.registerNetworkCallback(request, callback)
    awaitClose { manager.unregisterNetworkCallback(callback) }
}.distinctUntilChanged()

/** Addresses where the laptop with this id says it is. Keeps looking until cancelled. */
fun findLaptop(context: Context, hubId: String): Flow<Address> = callbackFlow {
    val manager = context.getSystemService(NsdManager::class.java)
    val executor = Dispatchers.IO.asExecutor()
    val details = mutableListOf<NsdManager.ServiceInfoCallback>()
    val listener = object : NsdManager.DiscoveryListener {
        override fun onServiceFound(service: NsdServiceInfo) {
            // Only the start of the id fits in the name. The full id is checked below.
            if (hubId.take(16) !in service.serviceName) return
            val callback = object : NsdManager.ServiceInfoCallback {
                override fun onServiceUpdated(info: NsdServiceInfo) {
                    if (info.attributes["hub"]?.decodeToString() != hubId) return
                    info.hostAddresses.filterIsInstance<Inet4Address>().forEach {
                        trySend(Address(it.hostAddress!!, info.port))
                    }
                }

                override fun onServiceLost() = Unit
                override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) = Unit
                override fun onServiceInfoCallbackUnregistered() = Unit
            }
            synchronized(details) { details += callback }
            manager.registerServiceInfoCallback(service, executor, callback)
        }

        override fun onServiceLost(service: NsdServiceInfo) = Unit
        override fun onDiscoveryStarted(serviceType: String) = Unit
        override fun onDiscoveryStopped(serviceType: String) = Unit
        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
            close()
        }
    }
    manager.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
    awaitClose {
        runCatching { manager.stopServiceDiscovery(listener) }
        synchronized(details) {
            details.forEach { runCatching { manager.unregisterServiceInfoCallback(it) } }
        }
    }
}

const val SERVICE_TYPE = "_oxideck._tcp"
