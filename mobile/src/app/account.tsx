import { Link } from "expo-router";
import { useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { apiOrigin, AuthError, authRequest } from "../api";
import { useSession } from "../features/identity/Session";

const steps = {
  login: { title: "Welcome back", action: "Sign in" },
  register: { title: "Create your account", action: "Send code" },
  verify: { title: "Check your email", action: "Verify email" },
  logout: { title: "Your account", action: "Sign out" },
};
type Step = keyof typeof steps;

export default function Account() {
  const session = useSession();
  const [form, setForm] = useState<Exclude<Step, "logout">>("login");
  const [email, setEmail] = useState("");
  const [secret, setSecret] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const step = session.signedIn ? "logout" : form;
  const verifying = step === "verify";
  const busy = working || session.busy;
  const label = verifying ? "Verification code" : "Password";

  function change(next: typeof form, message = "") {
    setSecret("");
    setError("");
    setNotice(message);
    setForm(next);
  }

  async function submit() {
    if (busy) return;
    const address = email.trim().toLowerCase();
    if (step !== "logout" && (!address || !secret)) {
      setError("Enter your email and " + label.toLowerCase() + ".");
      return;
    }
    setWorking(true);
    setError("");
    setNotice("");
    setSecret("");
    try {
      switch (step) {
        case "register":
          await authRequest("register", { email: address, password: secret });
          change("verify");
          break;
        case "verify":
          await authRequest("verify", { email: address, code: secret });
          change("login", "Email verified. Sign in to continue.");
          break;
        case "login":
          await session.login(address, secret);
          setEmail("");
          break;
        case "logout":
          await session.logout();
          change("login", "You’re signed out.");
      }
    } catch (reason) {
      const status = reason instanceof AuthError ? reason.status : 0;
      const messages = {
        login: "Check your email and password and try again.",
        register: "Check your email and password length and try again.",
        verify: "Check the code or request a new one.",
        logout: "We couldn’t confirm sign-out. Check your connection.",
      };
      if (step === "logout") setError(messages.logout);
      else if (status === 429) setError("Too many attempts. Try again later.");
      else if (status >= 400 && status < 500) setError(messages[step]);
      else setError("Account service unavailable. Please try again.");
    } finally {
      setWorking(false);
    }
  }

  return (
    <SafeAreaView style={s.screen}>
      <ScrollView contentContainerStyle={s.content} keyboardShouldPersistTaps="handled">
        <Link href="/" replace style={s.link}>‹  Coverage map</Link>
        <View style={s.hero}>
          <Text style={s.eyebrow}>SAGAPPS  /  ACCOUNT</Text>
          <Text accessibilityRole="header" style={s.title}>{steps[step].title}</Text>
          <Text style={s.body}>
            {verifying ? "Enter the six-digit code sent to your email. It expires in 10 minutes."
              : step === "logout" ? "Manage your measurements and collection choices."
              : "You can browse the map as a guest. Signing in keeps location sharing off."}
          </Text>
        </View>
        {!apiOrigin() ? <Text style={s.error}>Account service unavailable in this build.</Text> : (
          <View style={s.form}>
            {step === "logout" && (
              <View style={s.links}>
                <Link style={s.link} href="/measure">Measure</Link>
                <Link style={s.link} href="/history">History</Link>
                <Link style={s.link} href="/reports">Reports</Link>
                <Link style={s.link} href="/settings">Collection & privacy settings</Link>
              </View>
            )}
            {step !== "logout" && (
              <>
                <Text style={s.label}>Email</Text>
                <TextInput accessibilityLabel="Email" style={s.input} value={email}
                  autoCapitalize="none" autoCorrect={false} keyboardType="email-address"
                  autoComplete="email" editable={!busy} onChangeText={setEmail} />
                <Text style={s.label}>{label}</Text>
                <TextInput key={step} accessibilityLabel={label} style={s.input} value={secret}
                  autoCapitalize="none" autoCorrect={false} secureTextEntry={!verifying}
                  autoComplete={verifying ? "one-time-code" : step === "login" ? "current-password" : "new-password"}
                  keyboardType={verifying ? "number-pad" : "default"} maxLength={verifying ? 6 : 128}
                  editable={!busy} onChangeText={setSecret} onSubmitEditing={submit} />
                {step === "register" && (
                  <Text style={s.body}>Use 12–128 bytes. Most English letters count as one byte.</Text>
                )}
              </>
            )}
            {!!notice && <Text accessibilityLiveRegion="polite" style={s.body}>{notice}</Text>}
            {!!error && <Text accessibilityRole="alert" style={s.error}>{error}</Text>}
            <Pressable accessibilityRole="button" disabled={busy} onPress={submit}
              style={({ pressed }) => [s.primary, (pressed || busy) && s.muted]}>
              <Text style={s.action}>{busy ? "Please wait…" : steps[step].action}</Text>
            </Pressable>
            {step !== "logout" && (
              <View style={s.links}>
                <Pressable accessibilityRole="button" disabled={busy}
                  onPress={() => change(step === "login" ? "register" : "login")}>
                  <Text style={s.link}>{step === "login" ? "Create account" : "Back to sign in"}</Text>
                </Pressable>
                <Pressable accessibilityRole="button" disabled={busy}
                  onPress={() => change(verifying ? "register" : "verify")}>
                  <Text style={s.link}>{verifying ? "Request new code" : "I have a code"}</Text>
                </Pressable>
              </View>
            )}
          </View>
        )}
      </ScrollView>
    </SafeAreaView>
  );
}

const s = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#FAFAF5" },
  content: { width: "100%", maxWidth: 520, alignSelf: "center", padding: 22, gap: 22 },
  link: { fontSize: 16, color: "#005646", fontWeight: "700", paddingVertical: 15 },
  hero: { gap: 10, backgroundColor: "#DEF1E8", padding: 22, borderRadius: 22 },
  eyebrow: { color: "#005646", fontWeight: "800", letterSpacing: 1.8, fontSize: 12 },
  title: { color: "#123632", fontSize: 32, fontWeight: "700", letterSpacing: -0.8 },
  body: { color: "#35564F", fontSize: 16, lineHeight: 23 },
  form: { gap: 10 },
  label: { fontWeight: "700", fontSize: 16, marginTop: 6, color: "#123632" },
  input: { borderRadius: 14, backgroundColor: "#FFFFFF", color: "#123632", fontSize: 17,
    padding: 15, borderWidth: 1, borderColor: "#829B92" },
  primary: { marginTop: 12, backgroundColor: "#005E54", padding: 17, borderRadius: 14 },
  muted: { opacity: 0.65 },
  action: { textAlign: "center", fontWeight: "700", color: "#FFFFFF", fontSize: 17 },
  links: { flexDirection: "row", flexWrap: "wrap", justifyContent: "space-between", columnGap: 12 },
  error: { color: "#922D25", fontSize: 16, lineHeight: 23 },
});
