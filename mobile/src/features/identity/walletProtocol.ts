const uuid = "[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}";
const uuidPattern = new RegExp("^" + uuid + "$");
const address = "0x[0-9a-fA-F]{40}";
const callback = "sagapps://wallet-callback/";
const paths = {
  selected: new RegExp("^" + callback + "selected\\?state=(" + uuid + ")&address=(" + address + ")$"),
  signed: new RegExp("^" + callback + "signed\\?state=(" + uuid + ")&challenge_id=(" + uuid + ")&signature=(0x[0-9a-fA-F]{130})$"),
  cancelled: new RegExp("^" + callback + "cancelled\\?state=(" + uuid + ")(?:&challenge_id=(" + uuid + "))?$"),
};

export function isWalletCallback(url: string) {
  return url.startsWith(callback);
}

export function parseWalletCallback(url: string) {
  const selected = paths.selected.exec(url);
  if (selected?.[1] && selected[2]) return { kind: "selected", state: selected[1], address: selected[2] } as const;
  const signed = paths.signed.exec(url);
  if (signed?.[1] && signed[2] && signed[3]) {
    return { kind: "signed", state: signed[1], id: signed[2], signature: signed[3] } as const;
  }
  const cancelled = paths.cancelled.exec(url);
  if (cancelled?.[1]) return { kind: "cancelled", state: cancelled[1], id: cancelled[2] } as const;
  return null;
}

const walletScheme = "sagapps-test-wallet://";
export const selectWalletUrl = (state: string) => walletScheme + "select?state=" + state;
export const signWalletUrl = (state: string, id: string, message: string) =>
  walletScheme + "sign?state=" + state + "&challenge_id=" + id + "&message=" + encodeURIComponent(message);

type ChallengeReply = { challenge_id?: unknown; message?: unknown };

export function readChallenge(reply: ChallengeReply | null, selected: string, now: number) {
  const id = reply?.challenge_id;
  const message = reply?.message;
  if (typeof id !== "string" || !uuidPattern.test(id) || typeof message !== "string") {
    throw new Error("Invalid challenge");
  }
  const [domain, signer, separator, statement, gap, uri, version, chain, nonce, issued, expires, ...extra] =
    message.split("\n");
  const start = readTime(issued, "Issued At: ");
  const deadline = readTime(expires, "Expiration Time: ");
  if (domain !== "localhost wants you to sign in with your Ethereum account:" ||
      signer?.toLowerCase() !== selected.toLowerCase() || separator !== "" || gap !== "" ||
      statement !== "Link this test wallet to Sagapps for future test payouts." ||
      uri !== "URI: https://localhost/v1/me/wallet/confirm" || version !== "Version: 1" ||
      chain !== "Chain ID: 31337" || nonce !== "Nonce: " + id.replace(/-/g, "") ||
      deadline - start !== 300_000 || deadline <= now || extra.length) {
    throw new Error("Invalid challenge");
  }
  return { id, message, deadline };
}

function readTime(line: string | undefined, label: string) {
  return line?.startsWith(label) ? Date.parse(line.slice(label.length)) : NaN;
}

export function readMaskedWallet(value: unknown) {
  if (value === null || (typeof value === "string" && /^0x[0-9a-fA-F]{4}…[0-9a-fA-F]{4}$/.test(value))) {
    return value;
  }
  return undefined;
}
