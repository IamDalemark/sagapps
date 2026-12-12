package expo.modules.radio

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec

// The alias belongs to the app's Android UID. Neither the key nor a seed is exported.
internal object InstallationKey {
  private const val ALIAS = "sagapps.installation.v1"
  private fun store() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

  @Synchronized
  fun publicKey(): String {
    val keys = store()
    if (!keys.containsAlias(ALIAS)) {
      val generator = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore")
      generator.initialize(
        KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
          .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
          .setDigests(KeyProperties.DIGEST_SHA256)
          .build()
      )
      generator.generateKeyPair()
    }
    val point = (keys.getCertificate(ALIAS).publicKey as ECPublicKey).w
    val prefix = if (point.affineY.testBit(0)) "03" else "02"
    return prefix + point.affineX.toString(16).padStart(64, '0')
  }

  fun sign(canonical: String): String {
    val signer = Signature.getInstance("SHA256withECDSA")
    signer.initSign(store().getKey(ALIAS, null) as PrivateKey)
    signer.update(canonical.toByteArray(Charsets.UTF_8))
    return signer.sign().joinToString("") { "%02x".format(it) }
  }
}
