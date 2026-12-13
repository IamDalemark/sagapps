package ph.sagapps.testwallet;

import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.time.Instant;
import java.util.Arrays;
import org.bouncycastle.asn1.sec.SECNamedCurves;
import org.bouncycastle.crypto.digests.KeccakDigest;
import org.bouncycastle.crypto.digests.SHA256Digest;
import org.bouncycastle.crypto.params.ECDomainParameters;
import org.bouncycastle.crypto.params.ECPrivateKeyParameters;
import org.bouncycastle.crypto.signers.ECDSASigner;
import org.bouncycastle.crypto.signers.HMacDSAKCalculator;
import org.bouncycastle.util.BigIntegers;
import org.bouncycastle.util.encoders.Hex;

final class FixtureSigner {
    private static final ECDomainParameters CURVE =
        new ECDomainParameters(SECNamedCurves.getByName("secp256k1"));
    // The scalar 1 is public test data. This wallet cannot send transactions.
    private static final BigInteger KEY = BigInteger.ONE;
    static final String ADDRESS = address();

    static boolean accepts(String message, String id, Instant now) {
        if (message == null || message.length() > 1024) return false;
        String[] fields = message.split("\n", -1);
        if (fields.length != 11
            || !fields[0].equals("localhost wants you to sign in with your Ethereum account:")
            || !fields[1].equalsIgnoreCase(ADDRESS)
            || !fields[2].isEmpty()
            || !fields[3].equals("Link this test wallet to Sagapps for future test payouts.")
            || !fields[4].isEmpty()
            || !fields[5].equals("URI: https://localhost/v1/me/wallet/confirm")
            || !fields[6].equals("Version: 1")
            || !fields[7].equals("Chain ID: 31337")
            || !fields[8].equals("Nonce: " + id.replace("-", ""))
            || !fields[9].startsWith("Issued At: ")
            || !fields[10].startsWith("Expiration Time: ")) return false;
        try {
            Instant issued = Instant.parse(fields[9].substring("Issued At: ".length()));
            Instant expires = Instant.parse(fields[10].substring("Expiration Time: ".length()));
            return expires.equals(issued.plusSeconds(300)) && expires.isAfter(now);
        } catch (java.time.DateTimeException invalid) {
            return false;
        }
    }

    static String sign(String message) {
        byte[] payload = message.getBytes(StandardCharsets.UTF_8);
        byte[] header = ("\u0019Ethereum Signed Message:\n" + payload.length)
            .getBytes(StandardCharsets.UTF_8);
        byte[] hash = digest(header, payload);
        ECDSASigner signer = new ECDSASigner(new HMacDSAKCalculator(new SHA256Digest()));
        signer.init(true, new ECPrivateKeyParameters(KEY, CURVE));
        BigInteger[] signature = signer.generateSignature(hash);
        BigInteger r = signature[0];
        BigInteger s = signature[1];
        BigInteger order = CURVE.getN();

        // For ECDSA, k = (hash + r * key) / s. Ethereum v encodes the parity
        // of the ephemeral point, which flips when s is normalized.
        BigInteger nonce = new BigInteger(1, hash).add(r.multiply(KEY))
            .multiply(s.modInverse(order)).mod(order);
        var point = CURVE.getG().multiply(nonce).normalize();
        if (point.getAffineXCoord().toBigInteger().compareTo(order) >= 0) {
            throw new IllegalStateException("Unsupported Ethereum recovery ID");
        }
        boolean odd = point.getAffineYCoord().testBitZero();
        if (s.compareTo(order.shiftRight(1)) > 0) {
            s = order.subtract(s);
            odd = !odd;
        }
        byte[] compact = new byte[65];
        System.arraycopy(BigIntegers.asUnsignedByteArray(32, r), 0, compact, 0, 32);
        System.arraycopy(BigIntegers.asUnsignedByteArray(32, s), 0, compact, 32, 32);
        compact[64] = (byte) (odd ? 28 : 27);
        return "0x" + Hex.toHexString(compact);
    }

    private static String address() {
        byte[] publicKey = CURVE.getG().multiply(KEY).getEncoded(false);
        byte[] hash = digest(Arrays.copyOfRange(publicKey, 1, publicKey.length));
        return "0x" + Hex.toHexString(hash, 12, 20);
    }

    private static byte[] digest(byte[]... parts) {
        KeccakDigest keccak = new KeccakDigest(256);
        for (byte[] part : parts) keccak.update(part, 0, part.length);
        byte[] hash = new byte[32];
        keccak.doFinal(hash, 0);
        return hash;
    }

    private FixtureSigner() {}
}
