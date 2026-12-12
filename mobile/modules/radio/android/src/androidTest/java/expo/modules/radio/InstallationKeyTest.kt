package expo.modules.radio

import java.security.KeyFactory
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import org.junit.Assert.assertFalse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class InstallationKeyTest {
  @Test fun repeatCallsRetainTheKeyAndSignCanonicalUtf8() {
    // The dedicated instrumentation APK is installed fresh on each connected test run.
    val keys = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    assertFalse(keys.containsAlias("sagapps.installation.v1"))
    val payload = """{"signal_dbm":null,"test":"á"}"""
    val compressed = InstallationKey.publicKey()
    assertTrue(Regex("0[23][0-9a-f]{64}").matches(compressed))
    assertEquals(compressed, InstallationKey.publicKey())
    val signature = InstallationKey.sign(payload).chunked(2).map { it.toInt(16).toByte() }.toByteArray()
    val publicKey = keys.getCertificate("sagapps.installation.v1").publicKey
    val verifier = Signature.getInstance("SHA256withECDSA")
    verifier.initVerify(KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(publicKey.encoded)))
    verifier.update(payload.toByteArray(Charsets.UTF_8))
    assertTrue(verifier.verify(signature))
  }
}
