package com.nikgob.clockmanage

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.util.Base64
import org.json.JSONObject
import java.io.IOException
import java.math.BigInteger
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.SocketTimeoutException
import java.net.URI
import java.security.KeyFactory
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPublicKeySpec
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/** Everything the app remembers: the paired PC and the last snapshot. */
class Store(ctx: Context) {
    private val p: SharedPreferences = ctx.applicationContext.getSharedPreferences("cm", Context.MODE_PRIVATE)

    var host: String get() = p.getString("host", "") ?: ""; set(v) = p.edit().putString("host", v).apply()
    var port: Int get() = p.getInt("port", 47811); set(v) = p.edit().putInt("port", v).apply()
    var token: String get() = p.getString("token", "") ?: ""; set(v) = p.edit().putString("token", v).apply()
    var pcName: String get() = p.getString("pc", "") ?: ""; set(v) = p.edit().putString("pc", v).apply()
    var notify: Boolean get() = p.getBoolean("notify", true); set(v) = p.edit().putBoolean("notify", v).apply()
    /** The PC's colours (`theme` of the state): the app draws itself like the PC. */
    val theme: String? get() = p.getString("theme", null)
    /** The PC's interface language (`lang` of the state): the app speaks it too. */
    val lang: String? get() = p.getString("lang", null)
    /** The language chosen in the app's settings ("ru", "en"); empty: like the PC. */
    var langPref: String get() = p.getString("lang_pref", "") ?: ""; set(v) = p.edit().putString("lang_pref", v).apply()

    /** PC clock minus phone clock, measured on every sync. */
    var offset: Long get() = p.getLong("offset", 0); private set(v) = p.edit().putLong("offset", v).apply()
    /** PC time of the last successful sync. */
    var syncedAt: Long get() = p.getLong("synced", 0); private set(v) = p.edit().putLong("synced", v).apply()
    /** Phone time of the last attempt (success or not), to rate-limit background syncs. */
    var triedAt: Long get() = p.getLong("tried", 0); set(v) = p.edit().putLong("tried", v).apply()

    val paired get() = host.isNotEmpty() && token.isNotEmpty()

    /** Now on the PC clock. */
    fun now(): Long = System.currentTimeMillis() + offset

    fun snapshot(): Snapshot? {
        val raw = p.getString("snap", null) ?: return null
        return try { Snapshot.parse(raw) } catch (e: Exception) { null }
    }

    fun save(raw: String, snap: Snapshot, sentAt: Long, gotAt: Long) {
        // The PC stamps server_now right before it replies. A long poll first waits up to 25 s, so
        // "the middle of the request" would be off by half the wait: take the arrival time minus
        // half of the pure network time. An older PC doesn't report the wait: then assume the
        // stamp came at arrival (off by one-way latency at most, i.e. milliseconds on a LAN).
        val total = (gotAt - sentAt).coerceAtLeast(0)
        val held = if (snap.heldMs >= 0) snap.heldMs.coerceAtMost(total) else total
        val off = snap.serverNow - (gotAt - (total - held) / 2)
        val e = p.edit().putString("snap", raw).putLong("offset", off).putLong("synced", snap.serverNow)
        val o = JSONObject(raw)
        o.optJSONObject("theme")?.let { e.putString("theme", it.toString()) }
        o.optString("lang").takeIf { it.isNotEmpty() }?.let {
            e.putString("lang", it)
            I18n.pc = it
        }
        e.apply()
    }

    fun forget() {
        // Unpaired: the pairing screen speaks the phone's language again.
        p.edit().remove("token").remove("snap").remove("synced").remove("lang").apply()
        I18n.pc = null
    }
}

class ApiError(message: String, val unauthorized: Boolean = false) : IOException(message)

/** AES-256-GCM + HMAC-SHA256 matching `core/src/relay.rs` so tokens, phrases and plans stay private on Wi-Fi. */
object LanCrypto {
    private val rng = SecureRandom()

    fun sha256(data: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(data)

    fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it) }

    fun lanKey(token: String): ByteArray = sha256("clockmanage-lan-v1:$token".toByteArray(Charsets.UTF_8))

    fun pairLanKey(pin: String): ByteArray = sha256("clockmanage-pair-lan-v1:${pin.trim()}".toByteArray(Charsets.UTF_8))

    private val B64 = Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING

    fun b64(bytes: ByteArray): String = Base64.encodeToString(bytes, B64)

    /** Pairing v2: a one-off P-256 key of the phone. */
    fun newPairKey(): KeyPair = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()

    /** The public point, uncompressed SEC1 (0x04 ‖ x ‖ y), as `PairKey` in `core/src/relay.rs` reads it. */
    fun publicPoint(kp: KeyPair): ByteArray {
        val w = (kp.public as ECPublicKey).w
        return byteArrayOf(4) + fixed32(w.affineX) + fixed32(w.affineY)
    }

    private fun fixed32(n: BigInteger): ByteArray {
        val b = n.toByteArray()
        return when {
            b.size == 32 -> b
            b.size > 32 -> b.copyOfRange(b.size - 32, b.size)
            else -> ByteArray(32 - b.size) + b
        }
    }

    /**
     * The pairing key, as `pair_v2_key` in `core/src/relay.rs`: HKDF-SHA256 of the ECDH secret,
     * salted with both points (the PC's first) and bound to the PIN. Someone who recorded the
     * pairing can't get it by trying PINs: the ECDH secret is missing.
     */
    fun pairV2Key(kp: KeyPair, pcPublic: String, myPublic: ByteArray, pin: String): ByteArray {
        val raw = Base64.decode(pcPublic, B64)
        if (raw.size != 65 || raw[0] != 4.toByte()) throw IOException("bad key")
        val point = ECPoint(BigInteger(1, raw.copyOfRange(1, 33)), BigInteger(1, raw.copyOfRange(33, 65)))
        val pcKey = KeyFactory.getInstance("EC").generatePublic(ECPublicKeySpec(point, (kp.public as ECPublicKey).params))
        val ka = KeyAgreement.getInstance("ECDH")
        ka.init(kp.private)
        ka.doPhase(pcKey, true)
        return hkdf(raw + myPublic, ka.generateSecret(), "clockmanage-pair-v2:${pin.trim()}".toByteArray(Charsets.UTF_8))
    }

    /** RFC 5869 HKDF-SHA256, 32 bytes (one block). */
    private fun hkdf(salt: ByteArray, ikm: ByteArray, info: ByteArray): ByteArray {
        val extract = Mac.getInstance("HmacSHA256")
        extract.init(SecretKeySpec(salt, "HmacSHA256"))
        val prk = extract.doFinal(ikm)
        val expand = Mac.getInstance("HmacSHA256")
        expand.init(SecretKeySpec(prk, "HmacSHA256"))
        expand.update(info)
        expand.update(1.toByte())
        return expand.doFinal().copyOf(32)
    }

    fun seal(key: ByteArray, plain: ByteArray): String {
        val iv = ByteArray(12).also { rng.nextBytes(it) }
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, iv))
        val ct = c.doFinal(plain)
        val out = ByteArray(12 + ct.size)
        System.arraycopy(iv, 0, out, 0, 12)
        System.arraycopy(ct, 0, out, 12, ct.size)
        return Base64.encodeToString(out, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
    }

    fun open(key: ByteArray, sealed: String): ByteArray {
        val raw = Base64.decode(sealed, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
        if (raw.size < 28) throw IOException("bad message")
        val iv = raw.copyOfRange(0, 12)
        val ct = raw.copyOfRange(12, raw.size)
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, iv))
        return c.doFinal(ct)
    }

    fun lanMac(key: ByteArray, method: String, path: String, tsSec: Long, body: ByteArray): String {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        mac.update(method.toByteArray(Charsets.UTF_8))
        mac.update("\n".toByteArray(Charsets.UTF_8))
        mac.update(path.toByteArray(Charsets.UTF_8))
        mac.update("\n".toByteArray(Charsets.UTF_8))
        mac.update(tsSec.toString().toByteArray(Charsets.UTF_8))
        mac.update("\n".toByteArray(Charsets.UTF_8))
        mac.update(sha256(body))
        return hex(mac.doFinal())
    }
}

/** Tiny HTTP client for the PC API (no libraries: HttpURLConnection + org.json + javax.crypto). */
class Api(private val host: String, private val port: Int, private val token: String, private val clockOffsetMs: Long = 0L) {

    fun get(path: String, readTimeoutMs: Int = 8000): String = request("GET", path, null, readTimeoutMs)

    fun post(path: String, body: JSONObject): String = request("POST", path, body.toString(), 8000)

    /** Builds the `X-CM-Auth` header so the raw bearer token never crosses Wi-Fi. */
    fun authHeader(method: String, path: String, bodyBytes: ByteArray): String {
        val tsSec = (System.currentTimeMillis() + clockOffsetMs) / 1000L
        val mac = LanCrypto.lanMac(LanCrypto.lanKey(token), method, path, tsSec, bodyBytes)
        return "_.$tsSec.$mac"
    }

    private fun request(
        method: String,
        path: String,
        body: String?,
        readTimeoutMs: Int,
        pairKey: ByteArray? = null,
        outer: Map<String, String> = emptyMap(),
        crypto: String = "v1",
    ): String {
        val c = URI("http://$host:$port$path").toURL().openConnection() as HttpURLConnection
        val encKey = pairKey ?: token.takeIf { it.isNotEmpty() }?.let { LanCrypto.lanKey(it) }
        try {
            c.requestMethod = method
            c.connectTimeout = 3000
            c.readTimeout = readTimeoutMs
            c.useCaches = false
            val wireBody: ByteArray? = body?.let {
                val plain = it.toByteArray(Charsets.UTF_8)
                if (encKey != null) {
                    val o = JSONObject().put("sealed", LanCrypto.seal(encKey, plain))
                    outer.forEach { (k, v) -> o.put(k, v) }
                    o.toString().toByteArray(Charsets.UTF_8)
                } else {
                    plain
                }
            }
            if (encKey != null) {
                c.setRequestProperty("X-CM-Crypto", crypto)
            }
            if (token.isNotEmpty()) {
                c.setRequestProperty("X-CM-Auth", authHeader(method, path, wireBody ?: ByteArray(0)))
            }
            if (wireBody != null) {
                c.doOutput = true
                c.setRequestProperty("Content-Type", "application/json; charset=utf-8")
                c.outputStream.use { it.write(wireBody) }
            }
            val code = c.responseCode
            val rawText = (if (code < 400) c.inputStream else c.errorStream)?.bufferedReader()?.use { it.readText() } ?: ""
            val isEncrypted = c.getHeaderField("X-CM-Crypto")?.equals("v1", ignoreCase = true) == true
            val text = if (isEncrypted && encKey != null && rawText.isNotEmpty()) {
                try {
                    val sealed = JSONObject(rawText).getString("sealed")
                    String(LanCrypto.open(encKey, sealed), Charsets.UTF_8)
                } catch (e: Exception) {
                    throw ApiError(tr("android_net_error", "code" to code))
                }
            } else {
                rawText
            }
            if (code >= 400) {
                val msg = try { JSONObject(text).getString("error") } catch (e: Exception) { tr("android_net_error", "code" to code) }
                throw ApiError(msg, unauthorized = code == 401)
            }
            return text
        } catch (e: SocketTimeoutException) {
            throw ApiError(tr("android_net_the_pc_doesnt_answer"))
        } catch (e: ApiError) {
            throw e
        } catch (e: IOException) {
            throw ApiError(tr("android_main_no_connection_to_the_pc"))
        } finally {
            c.disconnect()
        }
    }

    companion object {
        fun of(s: Store) = Api(s.host, s.port, s.token, s.offset)

        /**
         * Exchange the PIN shown on the PC for a token. Returns (token, pc name). The PC hands out a
         * one-off ECDH point first (pairing v2); a PC without it gets the PIN-sealed request (v1).
         */
        fun pair(host: String, port: Int, pin: String): Pair<String, String> {
            val name = "${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL}".take(40)
            val body = JSONObject().put("pin", pin).put("name", name).toString()
            val api = Api(host, port, "")
            val pcPublic = try {
                JSONObject(api.request("GET", "/api/pair", null, 8000)).optString("pub").takeIf { it.isNotEmpty() }
            } catch (e: ApiError) {
                null
            }
            val text = if (pcPublic != null) {
                val kp = LanCrypto.newPairKey()
                val mine = LanCrypto.publicPoint(kp)
                val key = LanCrypto.pairV2Key(kp, pcPublic, mine, pin)
                api.request("POST", "/api/pair", body, 8000, pairKey = key, outer = mapOf("pub" to LanCrypto.b64(mine)), crypto = "v2")
            } else {
                api.request("POST", "/api/pair", body, 8000, pairKey = LanCrypto.pairLanKey(pin))
            }
            val r = JSONObject(text)
            return r.getString("token") to r.optString("pc_name", host)
        }
    }
}

/** A PC that answered the discovery broadcast. */
class FoundPc(val name: String, val host: String, val port: Int)

object Discovery {
    /** Broadcast `CLOCKMANAGE_DISCOVER` on the Wi-Fi and collect answers for [ms]. */
    fun find(ms: Int = 1500): List<FoundPc> {
        val out = linkedMapOf<String, FoundPc>()
        try {
            DatagramSocket().use { sock ->
                sock.broadcast = true
                sock.soTimeout = 300
                val msg = "CLOCKMANAGE_DISCOVER".toByteArray()
                val deadline = System.currentTimeMillis() + ms
                var lastSend = 0L
                val buf = ByteArray(512)
                while (System.currentTimeMillis() < deadline) {
                    if (System.currentTimeMillis() - lastSend > 500) {
                        lastSend = System.currentTimeMillis()
                        sock.send(DatagramPacket(msg, msg.size, InetAddress.getByName("255.255.255.255"), 47810))
                    }
                    try {
                        val p = DatagramPacket(buf, buf.size)
                        sock.receive(p)
                        val o = JSONObject(String(p.data, 0, p.length))
                        if (o.optString("app") == "clockmanage") {
                            val host = p.address.hostAddress ?: continue
                            out[host] = FoundPc(o.optString("name", host), host, o.optInt("port", 47811))
                        }
                    } catch (e: SocketTimeoutException) {
                        // keep listening until the deadline
                    } catch (e: org.json.JSONException) {
                        // not ours
                    }
                }
            }
        } catch (e: IOException) {
            // no network
        }
        return out.values.toList()
    }
}
