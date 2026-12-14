import Mapbox from "@rnmapbox/maps";
import { Link } from "expo-router";
import type { FeatureCollection, Point } from "geojson";
import { useEffect, useRef, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import {
  personalOfferEligibility,
  publicOffers,
  type MapArea,
  type PersonalOfferEligibility,
  type PublicOffer,
} from "../../api";
import { pilotCellCenter } from "../../boundaries";
import { useSession } from "../identity/Session";

export function formatSgp(amount: string): string {
  if (!/^-?\d+(?:\.\d+)?$/.test(amount)) return amount;
  return amount.includes(".") ? amount.replace(/\.?0+$/, "") : amount;
}

export function formatManilaTime(iso: string): string {
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return iso;
  const manila = new Date(ms + 8 * 3600_000);
  return `${manila.toISOString().slice(0, 10)} ${manila.toISOString().slice(11, 16)} Manila (UTC+8)`;
}

export function offerMarkers(offers: PublicOffer[]): FeatureCollection<Point> {
  return {
    type: "FeatureCollection",
    features: offers.map(offer => ({
      type: "Feature",
      id: offer.id,
      properties: {
        id: offer.id,
        cell: offer.cell,
        carrier: offer.carrier,
        label: `+${formatSgp(offer.bonus_sgp)} test SGP · ${offer.carrier}`,
      },
      geometry: { type: "Point", coordinates: pilotCellCenter(offer.cell) },
    })),
  };
}

export function OfferMarkers({
  offers,
  onSelect,
}: {
  offers: PublicOffer[];
  onSelect: (offerId: string) => void;
}) {
  if (offers.length === 0) return null;
  return (
    <Mapbox.ShapeSource
      id="bounty-offers"
      shape={offerMarkers(offers)}
      onPress={event => {
        const id = event.features[0]?.properties?.id;
        if (typeof id === "string") onSelect(id);
      }}
    >
      <Mapbox.CircleLayer
        id="bounty-outline"
        style={{
          circleRadius: 14,
          circleColor: "rgba(255, 255, 255, 0.92)",
          circleStrokeColor: "#005646",
          circleStrokeWidth: 2.5,
        }}
      />
      <Mapbox.SymbolLayer
        id="bounty-label"
        style={{
          textField: ["get", "label"],
          textColor: "#123632",
          textHaloColor: "#FFFFFF",
          textHaloWidth: 1.5,
          textOffset: [0, 1.8],
          textSize: 12,
        }}
      />
    </Mapbox.ShapeSource>
  );
}

export function usePublicOffers(area: string | undefined, enabled: boolean, offline: boolean) {
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<{
    area?: string;
    items: PublicOffer[];
    loading: boolean;
    failed: boolean;
  }>({ items: [], loading: false, failed: false });
  const seqRef = useRef(0);

  useEffect(() => {
    if (!enabled || !area || offline) {
      seqRef.current += 1;
      setState({ area, items: [], loading: false, failed: false });
      return;
    }
    const seq = ++seqRef.current;
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 15000);
    setState({ area, items: [], loading: true, failed: false });

    void publicOffers(area, controller.signal)
      .then(
        items => {
          if (controller.signal.aborted || seqRef.current !== seq) return;
          const now = Date.now();
          const active = items.filter(item => {
            const end = Date.parse(item.ends_at);
            return Number.isFinite(end) && end > now;
          });
          setState({ area, items: active, loading: false, failed: false });
        },
        () => {
          if (seqRef.current !== seq) return;
          setState({ area, items: [], loading: false, failed: true });
        },
      )
      .finally(() => clearTimeout(timer));

    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [area, enabled, offline, attempt]);

  if (!enabled || !area || offline || state.area !== area) {
    return {
      offers: [] as PublicOffer[],
      loading: enabled && !offline && Boolean(area) && state.loading,
      failed: false,
      retry: () => setAttempt(value => value + 1),
    };
  }

  return {
    offers: state.items,
    loading: state.loading,
    failed: state.failed,
    retry: () => setAttempt(value => value + 1),
  };
}

function eligibilityLabel(info: PersonalOfferEligibility): string {
  switch (info.eligibility) {
    case "bonus_eligible":
      return `Eligible for +${formatSgp(info.bonus_sgp)} test SGP bonus + ${formatSgp(info.base_sgp)} test SGP base.`;
    case "base_only":
      return `Not on this offer’s frozen roster — base ${formatSgp(info.base_sgp)} test SGP only.`;
    case "already_matched":
      return "Already matched this offer. Normal base rewards still apply.";
    case "closed":
      return "Offer closed.";
  }
}

export function Offers({
  area,
  enabled,
  toggle,
  offline,
  offers,
  loading,
  failed,
  retry,
  selectedOfferId,
  onSelectOffer,
}: {
  area?: MapArea;
  enabled: boolean;
  toggle: () => void;
  offline: boolean;
  offers: PublicOffer[];
  loading: boolean;
  failed: boolean;
  retry: () => void;
  selectedOfferId?: string;
  onSelectOffer: (offerId: string | undefined) => void;
}) {
  const { signedIn, accessToken } = useSession();
  const [loginPrompt, setLoginPrompt] = useState<{ offerId: string; intent: "eligibility" | "measure" } | null>(null);
  const [personal, setPersonal] = useState<Record<string, PersonalOfferEligibility>>({});
  const [checkingId, setCheckingId] = useState<string | null>(null);
  const [checkErrorId, setCheckErrorId] = useState<string | null>(null);
  const checkSeqRef = useRef(0);

  async function checkEligibility(offerId: string) {
    if (!signedIn) {
      setLoginPrompt({ offerId, intent: "eligibility" });
      return;
    }
    setLoginPrompt(null);
    const seq = ++checkSeqRef.current;
    setCheckingId(offerId);
    setCheckErrorId(null);
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 15000);
    try {
      const token = await accessToken();
      if (!token) {
        if (checkSeqRef.current === seq) setLoginPrompt({ offerId, intent: "eligibility" });
        return;
      }
      const result = await personalOfferEligibility(offerId, token, controller.signal);
      if (checkSeqRef.current === seq) {
        setPersonal(prev => ({ ...prev, [offerId]: result }));
      }
    } catch {
      if (checkSeqRef.current === seq) setCheckErrorId(offerId);
    } finally {
      clearTimeout(timer);
      if (checkSeqRef.current === seq) setCheckingId(null);
    }
  }

  return (
    <View style={styles.container}>
      <Pressable
        style={styles.switchRow}
        accessibilityRole="switch"
        accessibilityState={{ checked: enabled }}
        onPress={() => {
          setLoginPrompt(null);
          toggle();
        }}
      >
        <Text style={styles.switchTitle}>
          Gap opportunities (test SGP) · {enabled ? "On" : "Off"}
        </Text>
        <Text style={styles.muted}>Optional sampling offers in under-measured cells.</Text>
      </Pressable>

      {enabled && offline && (
        <Text accessibilityLiveRegion="polite" style={styles.muted}>
          Sampling offers are hidden while offline.
        </Text>
      )}

      {enabled && !offline && (
        <View style={styles.panel}>
          <Text style={styles.notice}>
            Sampling opportunity only — offers invite new tests in under-measured cells and never prove a service failure.
          </Text>
          <Text style={styles.notice}>
            Roster limit: Frozen at opening (up to 100 enrolled accounts). Later joiners earn base test SGP only and qualify for future offers.
          </Text>
          {loading && <Text accessibilityLiveRegion="polite">Loading sampling offers…</Text>}
          {failed && (
            <Pressable accessibilityRole="button" onPress={retry}>
              <Text style={styles.link}>Sampling offers unavailable. Try again</Text>
            </Pressable>
          )}
          {!loading && !failed && offers.length === 0 && (
            <Text>No active sampling offers in this area.</Text>
          )}
          {offers.map(offer => {
            const cellIndex = area ? area.cells.indexOf(offer.cell) : -1;
            const cellLabel = cellIndex >= 0 ? `Cell ${cellIndex + 1}` : offer.cell;
            const isSelected = selectedOfferId === offer.id;
            const eligibility = personal[offer.id];
            const promptHere = !signedIn && loginPrompt?.offerId === offer.id;

            return (
              <View
                key={offer.id}
                style={[styles.card, isSelected && styles.selectedCard]}
                accessibilityLabel={`${offer.carrier} ${cellLabel} +${formatSgp(offer.bonus_sgp)} test SGP bonus`}
              >
                <Pressable accessibilityRole="button" onPress={() => onSelectOffer(isSelected ? undefined : offer.id)}>
                  <Text style={styles.cardHeading}>
                    {offer.carrier} · {cellLabel} · +{formatSgp(offer.bonus_sgp)} test SGP bonus
                  </Text>
                </Pressable>
                <Text style={styles.body}>
                  Base +{formatSgp(offer.base_sgp)} test SGP · Test tokens have no cash value
                </Text>
                <Text style={styles.body}>Starts {formatManilaTime(offer.starts_at)}</Text>
                <Text style={styles.body}>Expires {formatManilaTime(offer.ends_at)}</Text>
                <Text style={styles.body}>
                  Eligible methods: {offer.eligible_modalities.join(", ")} · Normal travel only
                </Text>
                <Text style={styles.muted}>{offer.terms}</Text>

                <View style={styles.actions}>
                  <Pressable
                    accessibilityRole="button"
                    disabled={checkingId === offer.id}
                    onPress={() => void checkEligibility(offer.id)}
                  >
                    <Text style={styles.link}>
                      {checkingId === offer.id ? "Checking eligibility…" : "Check my eligibility"}
                    </Text>
                  </Pressable>
                  {signedIn ? (
                    <Link href="/measure" style={styles.link}>Contribute measurement</Link>
                  ) : (
                    <Pressable
                      accessibilityRole="button"
                      onPress={() => setLoginPrompt({ offerId: offer.id, intent: "measure" })}
                    >
                      <Text style={styles.link}>Contribute measurement</Text>
                    </Pressable>
                  )}
                </View>

                {eligibility && (
                  <Text accessibilityLiveRegion="polite" style={styles.eligibility}>
                    {eligibilityLabel(eligibility)}
                  </Text>
                )}
                {checkErrorId === offer.id && (
                  <Text accessibilityLiveRegion="polite" style={styles.error}>
                    Couldn’t check personal eligibility. Try again.
                  </Text>
                )}
                {promptHere && (
                  <View style={styles.loginPrompt} accessibilityLiveRegion="polite">
                    <Text style={styles.body}>
                      {loginPrompt.intent === "eligibility"
                        ? "Personal roster eligibility is private to your account."
                        : "Contributing a measurement requires an enrolled account."}
                    </Text>
                    <Link href="/account" style={styles.link}>
                      {loginPrompt.intent === "eligibility"
                        ? "Sign in to check personal eligibility"
                        : "Sign in to measure"}
                    </Link>
                  </View>
                )}
              </View>
            );
          })}
        </View>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  container: { gap: 10 },
  switchRow: { padding: 14, borderRadius: 12, backgroundColor: "#E6EDEA", gap: 4 },
  switchTitle: { color: "#123632", fontWeight: "700", fontSize: 16 },
  panel: { gap: 10 },
  notice: { color: "#35564F", fontSize: 14, lineHeight: 20 },
  card: { padding: 14, borderRadius: 12, backgroundColor: "#FFFFFF", borderWidth: 1, borderColor: "#B7C7C1", gap: 6 },
  selectedCard: { borderColor: "#005646", borderWidth: 2, backgroundColor: "#F3FAF6" },
  cardHeading: { color: "#123632", fontWeight: "700", fontSize: 16 },
  body: { color: "#123632", fontSize: 14, lineHeight: 20 },
  muted: { color: "#425C57", fontSize: 14, lineHeight: 20 },
  actions: { flexDirection: "row", flexWrap: "wrap", gap: 16, marginTop: 4 },
  link: { color: "#005646", fontWeight: "700", fontSize: 15, paddingVertical: 8 },
  eligibility: { color: "#005646", fontWeight: "700", fontSize: 14 },
  error: { color: "#922D25", fontSize: 14 },
  loginPrompt: { padding: 10, borderRadius: 8, backgroundColor: "#DEF1E8", gap: 4 },
});
