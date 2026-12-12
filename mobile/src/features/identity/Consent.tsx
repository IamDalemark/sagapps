import { useState } from "react";
import { Pressable, StyleSheet, Switch, Text, View } from "react-native";
import { off, policy, saveConsent, withdraw, type Member } from "./collection";
import { useSession } from "./Session";

export function Consent({ member, onSaved }: { member: Member; onSaved(next: Member): void }) {
  const session = useSession();
  const [choices, setChoices] = useState<typeof off>(member.consent);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState(false);
  const disabled = saving || session.busy;

  async function save(revoke: boolean) {
    if (disabled) return;
    setSaving(true);
    setMessage("");
    try {
      if (revoke) {
        setChoices(off);
        setPending(true);
        onSaved(await withdraw(member.id, session.accessToken));
        setPending(false);
        setMessage("Collection is off. Queued measurements were discarded.");
      } else {
        const token = await session.accessToken();
        if (!token) throw new Error("Session unavailable");
        onSaved(await saveConsent(member, choices, token));
        setMessage("Choices saved.");
      }
    } catch {
      setMessage(revoke ? "Collection paused on this phone. Reconnect to confirm withdrawal."
        : "Couldn’t save your choices. Reopen settings and try again.");
    } finally {
      setSaving(false);
    }
  }

  function toggle(key: keyof typeof off, name: string, enabled: boolean) {
    return (
      <View style={s.row}>
        <Text style={s.label}>{name}</Text>
        <Switch accessibilityLabel={name} accessibilityRole="switch" value={choices[key]}
          accessibilityState={{ disabled: disabled || pending || !enabled, checked: choices[key] }}
          disabled={disabled || pending || !enabled} trackColor={{ true: "#005E54" }}
          onValueChange={value => {
            setMessage("");
            if (key === "manual" && !value) {
              if (member.consent.manual) void save(true);
              else setChoices(off);
            } else {
              const next = { ...choices, [key]: value };
              if (!next.background) next.probes = false;
              setChoices(next);
            }
          }} />
      </View>
    );
  }

  return (
    <View style={s.section}>
      <Text style={s.heading}>Measurement choices</Text>
      <Text style={s.body}>Policy {policy} · Only enrolled contributors can collect measurements.</Text>
      {member.enrolled && (
        <>
          {toggle("manual", "Manual measurements", true)}
          {toggle("background", "Background collection", choices.manual)}
          {toggle("probes", "Automatic speed tests", choices.background)}
          <Text style={s.body}>Save to apply your choices. Turning off manual measurements withdraws all consent immediately.</Text>
          <Pressable accessibilityRole="button" disabled={disabled || !choices.manual || pending}
            onPress={() => save(false)} style={[s.button, (disabled || !choices.manual || pending) && s.muted]}>
            <Text style={s.action}>Save choices</Text>
          </Pressable>
        </>
      )}
      {(member.consent.manual || pending) && (
        <Pressable accessibilityRole="button" disabled={disabled} onPress={() => save(true)}>
          <Text style={s.link}>{pending ? "Retry withdrawal" : "Withdraw consent"}</Text>
        </Pressable>
      )}
      {!!message && <Text accessibilityLiveRegion="polite" style={s.body}>{message}</Text>}
    </View>
  );
}

const s = StyleSheet.create({
  section: { gap: 12 },
  heading: { color: "#123632", fontSize: 21, fontWeight: "700" },
  row: { flexDirection: "row", gap: 10, alignItems: "center", minHeight: 48 },
  label: { flex: 1, color: "#123632", fontSize: 16, fontWeight: "600" },
  body: { fontSize: 16, lineHeight: 23, color: "#35564F" },
  button: { padding: 16, borderRadius: 14, backgroundColor: "#005E54" },
  action: { fontSize: 17, color: "#FFF", fontWeight: "700", textAlign: "center" },
  link: { fontSize: 16, fontWeight: "700", color: "#005646", paddingVertical: 15 },
  muted: { opacity: 0.6 },
});
