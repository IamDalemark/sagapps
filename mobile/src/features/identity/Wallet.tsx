import * as Linking from "expo-linking";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { requestId } from "../../../modules/radio";
import { AuthError } from "../../api";
import { memberRequest } from "./member";
import { isWalletCallback, parseWalletCallback, readChallenge, readMaskedWallet, selectWalletUrl, signWalletUrl } from "./walletProtocol";

type Phase = "starting" | "selecting" | "requesting" | "signing" | "confirming" | "unlinking";
type Attempt = { phase: Phase; state: string; token?: string; id?: string; deadline: number };
type Props = {
  memberId: string;
  initialWallet?: string | null;
  accessToken(): Promise<string | null>;
  onStatusSaved(address: string | null): void;
};
const stale = "That wallet reply is no longer active. Start a new link if needed.";
const freshSignIn = "Sign out and sign back in, then try again within five minutes.";

export function Wallet({ memberId, initialWallet, accessToken, onStatusSaved }: Props) {
  const active = useRef<Attempt | null>(null);
  const mounted = useRef(false);
  const [phase, setPhase] = useState<Phase | null>(null);
  const [masked, setMasked] = useState(initialWallet);
  const [statusError, setStatusError] = useState(initialWallet === undefined);
  const [feedback, setFeedback] = useState("");
  const [confirmUnlink, setConfirmUnlink] = useState(false);

  async function reloadStatus() {
    setStatusError(false);
    setMasked(undefined);
    try {
      const token = await accessToken();
      if (!token) throw new AuthError(401);
      const profile = await memberRequest(token, "GET", "");
      if (profile?.id !== memberId) throw new Error("Account changed");
      const address = readMaskedWallet(profile.wallet);
      if (address === undefined) throw new Error("Invalid wallet status");
      if (mounted.current) {
        setMasked(address);
        onStatusSaved(address);
      }
    } catch {
      if (mounted.current) setStatusError(true);
    }
  }

  function finish(attempt: Attempt, message: string) {
    if (active.current !== attempt) return;
    active.current = null;
    setPhase(null);
    setFeedback(message);
  }

  function advance(attempt: Attempt, next: Phase) {
    attempt.phase = next;
    setPhase(next);
    setFeedback("");
  }

  function start(next: Phase): Attempt | null {
    if (active.current) return null;
    const attempt = { state: requestId(), phase: next, deadline: Date.now() + 300_000 };
    active.current = attempt;
    setConfirmUnlink(false);
    advance(attempt, next);
    return attempt;
  }

  async function connect() {
    const attempt = start("starting");
    if (!attempt) return;
    try {
      const token = await accessToken();
      if (active.current !== attempt) return;
      if (!token) throw new AuthError(401);
      attempt.token = token;
      advance(attempt, "selecting");
      await Linking.openURL(selectWalletUrl(attempt.state));
    } catch (error) {
      if (attempt.phase === "starting" || attempt.phase === "selecting") {
        finish(attempt, error instanceof AuthError ? freshSignIn : "Couldn’t open the local test wallet.");
      }
    }
  }

  const onWalletReply = useEffectEvent(async (url: string) => {
    if (!isWalletCallback(url)) return;
    const reply = parseWalletCallback(url);
    const attempt = active.current;
    if (!reply || !attempt?.token || reply.state !== attempt.state) {
      setFeedback(stale);
      return;
    }
    const selecting = attempt.phase === "selecting";
    const signing = attempt.phase === "signing";
    if ((reply.kind === "selected" && !selecting) ||
        (reply.kind !== "selected" && reply.id !== attempt.id) ||
        (reply.kind === "signed" && !signing) ||
        (reply.kind === "cancelled" && !selecting && !signing)) {
      setFeedback(stale);
      return;
    }
    if (Date.now() >= attempt.deadline) {
      finish(attempt, "The wallet request expired. Start a new link.");
      return;
    }
    if (reply.kind === "cancelled") {
      finish(attempt, "Wallet link cancelled.");
      return;
    }
    if (reply.kind === "selected") {
      advance(attempt, "requesting");
      try {
        const response = await memberRequest(attempt.token, "POST", "/wallet/challenge", { address: reply.address });
        if (active.current !== attempt) return;
        const challenge = readChallenge(response, reply.address, Date.now());
        attempt.id = challenge.id;
        attempt.deadline = Math.min(challenge.deadline, attempt.deadline);
        advance(attempt, "signing");
        await Linking.openURL(signWalletUrl(attempt.state, challenge.id, challenge.message));
      } catch (error) {
        if (attempt.phase === "requesting" || attempt.phase === "signing") {
          finish(attempt, error instanceof AuthError && [401, 403].includes(error.status)
            ? freshSignIn : "Couldn’t start wallet signing. Try again.");
        }
      }
      return;
    }
    advance(attempt, "confirming");
    try {
      const result = await memberRequest(attempt.token, "POST", "/wallet/confirm", {
        challenge_id: reply.id, signature: reply.signature,
      });
      if (result?.linked !== true) throw new Error("Wallet link unconfirmed");
      if (active.current !== attempt) return;
      await reloadStatus();
      finish(attempt, "Test wallet linked.");
    } catch (error) {
      if (active.current !== attempt) return;
      await reloadStatus();
      finish(attempt, error instanceof AuthError && error.status === 409
        ? "This wallet is already linked. Choose a different test wallet."
        : "Couldn’t confirm the link. " + freshSignIn);
    }
  });

  useEffect(() => {
    mounted.current = true;
    const sub = Linking.addEventListener("url", ({ url }) => { void onWalletReply(url); });
    return () => {
      mounted.current = false;
      active.current = null;
      sub.remove();
    };
    // This subscription uses the current render through the effect event.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const attempt = active.current;
    if (!attempt || (phase !== "selecting" && phase !== "signing")) return;
    const timer = setTimeout(() => {
      if (attempt.phase === phase) finish(attempt, "The wallet request expired. Start a new link.");
    }, Math.max(0, attempt.deadline - Date.now()));
    return () => clearTimeout(timer);
  }, [phase]);

  async function unlink() {
    const attempt = start("unlinking");
    if (!attempt) return;
    try {
      const token = await accessToken();
      if (active.current !== attempt) return;
      if (!token) throw new AuthError(401);
      const result = await memberRequest(token, "DELETE", "/wallet");
      if (result?.linked !== false) throw new Error("Wallet unlink unconfirmed");
      if (active.current !== attempt) return;
      await reloadStatus();
      finish(attempt, "Test wallet unlinked.");
    } catch {
      if (active.current !== attempt) return;
      await reloadStatus();
      finish(attempt, "Couldn’t confirm the unlink. " + freshSignIn);
    }
  }

  const canCancel = phase === "starting" || phase === "selecting" || phase === "requesting" || phase === "signing";
  const status = phase === "selecting" ? "Choose a wallet in the local test wallet app."
    : phase === "signing" ? "Approve the message in the local test wallet app."
    : phase ? "Checking with Sagapps…" : null;

  return (
    <View style={s.card}>
      <Text accessibilityRole="header" style={s.heading}>Test wallet</Text>
      <Text style={s.body}>A wallet is optional. Your test wallet address and test payments may be publicly visible on-chain. Link a wallet from the local test wallet app to receive future test payouts.</Text>
      {typeof masked === "string" && <Text style={s.body}>Linked wallet {masked}</Text>}
      {masked === null && <Text style={s.body}>No wallet linked.</Text>}
      {!!status && <Text accessibilityLiveRegion="polite" style={s.body}>{status}</Text>}
      {!!feedback && <Text accessibilityLiveRegion="polite" style={s.body}>{feedback}</Text>}
      {!phase && masked === undefined && (statusError
        ? <Pressable accessibilityRole="button" onPress={reloadStatus}><Text style={s.link}>Retry wallet status</Text></Pressable>
        : <Text style={s.body}>Checking wallet status…</Text>)}
      {!phase && masked !== undefined && !confirmUnlink && (
        <Pressable accessibilityRole="button" onPress={connect}>
          <Text style={s.link}>{masked ? "Change test wallet" : "Link test wallet"}</Text>
        </Pressable>
      )}
      {!phase && typeof masked === "string" && !confirmUnlink && (
        <Pressable accessibilityRole="button" onPress={() => setConfirmUnlink(true)}>
          <Text style={s.link}>Unlink test wallet</Text>
        </Pressable>
      )}
      {confirmUnlink && (
        <>
          <Text style={s.body}>Future payouts will wait until you link a wallet again.</Text>
          <Pressable accessibilityRole="button" onPress={unlink}><Text style={s.link}>Confirm unlink</Text></Pressable>
          <Pressable accessibilityRole="button" onPress={() => setConfirmUnlink(false)}><Text style={s.link}>Keep wallet</Text></Pressable>
        </>
      )}
      {canCancel && (
        <Pressable accessibilityRole="button" onPress={() => {
          if (active.current && active.current.phase === phase) finish(active.current, "Wallet link cancelled.");
        }}>
          <Text style={s.link}>Cancel wallet link</Text>
        </Pressable>
      )}
    </View>
  );
}

const s = StyleSheet.create({
  card: { padding: 20, gap: 12, backgroundColor: "#DEF1E8", borderRadius: 22 },
  heading: { color: "#123632", fontWeight: "700", fontSize: 20 },
  body: { fontSize: 16, color: "#35564F", lineHeight: 23 },
  link: { color: "#005646", fontWeight: "700", fontSize: 16, paddingVertical: 12 },
});
