import { Link } from "expo-router";
import { useEffect, useRef, useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { Consent } from "../features/identity/Consent";
import { deleteMember, loadMember, type Member } from "../features/identity/collection";
import { useSession } from "../features/identity/Session";
import { Wallet } from "../features/identity/Wallet";
import { BackgroundCollection } from "../features/measurements/BackgroundCollection";

export default function Settings() {
  const { signedIn, busy, accessToken, removeSession } = useSession();
  const [member, setMember] = useState<Member | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [failure, setFailure] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState("");
  const currentToken = useRef(accessToken);
  useEffect(() => { currentToken.current = accessToken; }, [accessToken]);
  useEffect(() => {
    let active = true;
    setMember(null);
    setFailure(false);
    setConfirm(false);
    if (signedIn) {
      void currentToken.current().then(token => {
        if (!token) throw new Error("Session unavailable");
        return loadMember(token);
      }).then(result => {
        if (active) setMember(result);
      }).catch(() => {
        if (active) setFailure(true);
      });
    }
    return () => { active = false; };
  }, [attempt, signedIn]);

  async function erase() {
    if (!member || !confirm || deleting) return;
    setDeleting(true);
    try {
      const token = await accessToken();
      if (!token) throw new Error("Session unavailable");
      await deleteMember(member.id, token);
      await removeSession();
    } catch {
      setError("Deletion wasn’t confirmed. Sign out and sign back in, then try again within five minutes.");
      setConfirm(false);
    } finally {
      setDeleting(false);
    }
  }

  return (
    <SafeAreaView style={s.screen}>
      <ScrollView contentContainerStyle={s.content}>
        <View style={s.nav}>
          <Link href="/account" replace style={s.link}>‹  Account</Link>
          <Link href="/" replace style={s.link}>Coverage map</Link>
        </View>
        <Text accessibilityRole="header" style={s.title}>Collection & privacy</Text>
        {!signedIn ? <Text style={s.body}>Sign in to manage your choices.</Text> : failure ? (
          <Pressable accessibilityRole="button" onPress={() => setAttempt(n => n + 1)}>
            <Text style={s.link}>Settings unavailable. Try again</Text>
          </Pressable>
        ) : !member ? <Text style={s.body}>Checking settings…</Text> : (
          <>
            <View style={s.card}>
              <Text style={s.heading}>{member.enrolled ? "Pilot contributor" : "Not enrolled"}</Text>
              <Text style={s.body}>To compare mobile coverage, Sagapps groups measurements by area and week. Your phone converts your precise location to a map cell before saving it.</Text>
              <Text style={s.body}>Each sample includes time, cell, carrier, network type, signal, service state, context and any speed or latency results. Mapbox receives requests for areas you view.</Text>
              <Text style={s.body}>Background checks may run every 30 minutes. Speed tests use up to 5 MiB of payload per day plus network overhead. Mobile data charges may apply.</Text>
              <Text style={s.body}>Private measurements and receipts are kept for up to 30 days. Withdrawal stops collection and discards unsent samples. Previously accepted data stays until expiry or deletion.</Text>
            </View>
            {!deleting && (
              <Consent member={member} onSaved={saved => setMember(current =>
                current?.id === saved.id ? { ...saved, maskedWallet: current.maskedWallet } : current
              )} />
            )}
            {!deleting && <BackgroundCollection member={member} accessToken={accessToken} />}
            {!deleting && (
              <Wallet key={member.id} memberId={member.id}
                initialWallet={member.maskedWallet} accessToken={accessToken}
                onStatusSaved={maskedWallet => setMember(current =>
                  current?.id === member.id ? { ...current, maskedWallet } : current
                )} />
            )}
            <View style={s.danger}>
              <Text style={s.heading}>Delete account</Text>
              <Text style={s.body}>Sign in within five minutes of deletion. Private evidence and account links are removed within 24 hours. Encrypted backups expire within 30 days.</Text>
              <Text style={s.body}>Published totals, contract roots and completed transfers remain public. A linked wallet address and payments can be visible on-chain. Unclaimed test rewards lapse. Transfers already sent may still settle.</Text>
              {confirm && (
                <Pressable accessibilityRole="button" disabled={deleting} onPress={() => setConfirm(false)}>
                  <Text style={s.link}>Keep account</Text>
                </Pressable>
              )}
              <Pressable accessibilityRole="button" disabled={busy || deleting}
                onPress={() => confirm ? erase() : setConfirm(true)}>
                <Text style={s.delete}>{confirm ? "Permanently delete account" : "Delete account"}</Text>
              </Pressable>
              {!!error && <Text accessibilityRole="alert" style={s.body}>{error}</Text>}
            </View>
          </>
        )}
      </ScrollView>
    </SafeAreaView>
  );
}

const s = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#FAFAF5" },
  content: { padding: 22, gap: 22, maxWidth: 560, width: "100%", alignSelf: "center" },
  nav: { flexDirection: "row", flexWrap: "wrap", gap: 10, justifyContent: "space-between" },
  title: { color: "#123632", fontWeight: "700", fontSize: 30, letterSpacing: -0.8 },
  heading: { color: "#123632", fontWeight: "700", fontSize: 20 },
  card: { padding: 20, gap: 12, backgroundColor: "#DEF1E8", borderRadius: 22 },
  danger: { paddingTop: 20, borderTopWidth: 1, borderColor: "#B5C8C0", gap: 10 },
  body: { fontSize: 16, color: "#35564F", lineHeight: 23 },
  link: { color: "#005646", fontWeight: "700", fontSize: 16, paddingVertical: 15 },
  delete: { color: "#922D25", fontWeight: "700", fontSize: 16, paddingVertical: 15 },
});
