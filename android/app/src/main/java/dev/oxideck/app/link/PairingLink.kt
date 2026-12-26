package dev.oxideck.app.link

import java.net.URI

/** What the QR picture on the laptop says. */
data class PairingLink(
    val hosts: List<String>,
    val port: Int,
    /** SHA-256 of the laptop's certificate, in hex. */
    val hubId: String,
    val code: String,
) {
    companion object {
        /** Null if this isn't an OxiDeck code. */
        fun parse(text: String): PairingLink? {
            val uri = runCatching { URI(text.trim()) }.getOrNull() ?: return null
            if (uri.scheme != "oxideck" || uri.host != "pair") return null
            val values = uri.query.orEmpty().split('&').associate {
                it.substringBefore('=') to it.substringAfter('=', "")
            }
            return PairingLink(
                hosts = values["host"].orEmpty().split(',').filter(String::isNotEmpty),
                port = values["port"]?.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null,
                hubId = values["hub"]?.takeIf(Regex("[0-9a-f]{64}")::matches) ?: return null,
                code = values["code"]?.takeIf(String::isNotEmpty) ?: return null,
            )
        }
    }
}
