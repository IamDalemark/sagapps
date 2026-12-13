import { Pressable, StyleSheet, Text, View } from "react-native";

export type EvidenceLevel = "insufficient_data" | "limited_evidence" | "sufficient_evidence";
export type ServiceStatus = "mostly_available" | "intermittent" | "observed_dead_zone";

export type Metric<T> = {
  value: T | null;
  count: number | null;
  evidence: EvidenceLevel;
};

export type ServiceMetric = Metric<number> & {
  status: ServiceStatus | null;
};

export type SliceMetrics = {
  service: ServiceMetric;
  download_mbps: Metric<number>;
  upload_mbps: Metric<number>;
  latency_ms: Metric<number>;
  lte_rsrp_dbm: Metric<number>;
  nr_ss_rsrp_dbm: Metric<number>;
};

export type CarrierSummary = {
  week: string;
  count_unit: string;
  median_method: string;
  service_method: string;
  metrics: SliceMetrics;
};

export type DeadZoneSlice = {
  cell: string;
  carrier: string;
  band: number;
  context: string;
  failure_percent: number;
  observation_count: number;
  confidence: EvidenceLevel;
  status: ServiceStatus;
};

export type SliceRow = {
  cell: string;
  carrier: string;
  band: number;
  context: string;
  metrics: SliceMetrics;
};

export type CarrierPairComparison = {
  carrier_a: string;
  carrier_b: string;
  metric: string;
  metric_name: string;
  unit: string;
  comparable: boolean;
  intersection_size: number;
  overlapping_cells: string[];
  carrier_a_value: number | null;
  carrier_a_count: number | null;
  carrier_b_value: number | null;
  carrier_b_count: number | null;
  better_carrier: string | null;
  status: string;
};

export type PeakComparison = {
  cell: string;
  carrier: string;
  context: string;
  metric: string;
  metric_name: string;
  unit: string;
  bands: {
    band: number;
    band_label: string;
    value: number;
    count: number;
    confidence: EvidenceLevel;
  }[];
  best_band: number;
  worst_band: number;
};

export type ReportPayload = {
  methodology_version: number;
  limitations: string[];
  release: {
    id: string;
    version: number;
    method: string;
    cutoff: string;
    generated_at: string;
    digest: string;
    delayed: boolean;
  };
  params: {
    area: string;
    week: string;
    carriers: string[];
    band: number | null;
    context: string | null;
    metric: string | null;
  };
  configured_cell_count: number;
  publishable_cell_count: number;
  carrier_columns: Record<string, CarrierSummary>;
  dead_zones: DeadZoneSlice[];
  slices: SliceRow[];
  carrier_comparisons: CarrierPairComparison[];
  peak_comparisons: PeakComparison[];
  report_digest: string;
};

export type ReportRun = {
  id: string;
  grant_id: string;
  area: string;
  week: string;
  release_id: string;
  methodology_version: number;
  digest: string;
  status: string;
  created_at: string;
  report: ReportPayload;
};

const CONFIDENCE_LABELS: Record<EvidenceLevel, string> = {
  insufficient_data: "Insufficient data",
  limited_evidence: "Limited evidence",
  sufficient_evidence: "Sufficient evidence",
};

const SERVICE_LABELS: Record<ServiceStatus, string> = {
  mostly_available: "Mostly available",
  intermittent: "Intermittent",
  observed_dead_zone: "Observed dead zone",
};

const BAND_LABELS: Record<number, string> = {
  0: "00:00–06:00 PHT",
  1: "06:00–12:00 PHT",
  2: "12:00–18:00 PHT",
  3: "18:00–24:00 PHT",
};

function formatMetric(value: number | null, count: number | null, unit: string, evidence: EvidenceLevel, decimals = 1): string {
  if (value === null || count === null) {
    return `${CONFIDENCE_LABELS[evidence]} (suppressed)`;
  }
  const formatted = decimals === 0 ? String(Math.round(value)) : value.toFixed(decimals);
  return `${formatted} ${unit} · n=${count} · ${CONFIDENCE_LABELS[evidence]}`;
}

type Props = {
  run: ReportRun;
  exporting: boolean;
  exportNotice?: string;
  onExportCsv: () => void;
};

export function ReportTable({ run, exporting, exportNotice, onExportCsv }: Props) {
  const { report } = run;
  const carriers = Object.keys(report.carrier_columns).sort();

  return (
    <View style={s.container}>
      <View style={s.card}>
        <Text accessibilityRole="header" style={s.heading}>
          Authorized area report
        </Text>
        <Text style={s.body}>
          Area {report.params.area} · Week of {report.params.week}
        </Text>
        <Text style={s.body}>
          Publishable cells: {report.publishable_cell_count} of {report.configured_cell_count} configured cells
        </Text>
        <Text selectable style={s.detail}>
          Report digest: {report.report_digest}
        </Text>
        <Text selectable style={s.detail}>
          Release {report.release.id} · Methodology v{report.methodology_version}
        </Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Export report as CSV"
          disabled={exporting}
          onPress={onExportCsv}
          style={({ pressed }) => [s.button, (pressed || exporting) && s.muted]}
        >
          <Text style={s.buttonLabel}>{exporting ? "Exporting CSV…" : "Export CSV"}</Text>
        </Pressable>
        {!!exportNotice && (
          <Text accessibilityLiveRegion="polite" style={s.notice}>
            {exportNotice}
          </Text>
        )}
      </View>

      <View style={s.card}>
        <Text accessibilityRole="header" style={s.heading}>
          Carrier columns
        </Text>
        {carriers.length === 0 ? (
          <Text style={s.body}>No carrier columns selected.</Text>
        ) : (
          carriers.map(carrier => {
            const summary = report.carrier_columns[carrier];
            if (!summary) return null;
            const m = summary.metrics;
            const svcStatus = m.service.status ? ` · ${SERVICE_LABELS[m.service.status]}` : "";
            return (
              <View
                key={carrier}
                accessible
                accessibilityLabel={`${carrier} area summary`}
                style={s.block}
              >
                <Text style={s.subheading}>{carrier}</Text>
                <Text style={s.rowText}>
                  Service failure: {formatMetric(m.service.value, m.service.count, "%", m.service.evidence, 1)}{svcStatus}
                </Text>
                <Text style={s.rowText}>
                  Download: {formatMetric(m.download_mbps.value, m.download_mbps.count, "Mbps", m.download_mbps.evidence, 1)}
                </Text>
                <Text style={s.rowText}>
                  Upload: {formatMetric(m.upload_mbps.value, m.upload_mbps.count, "Mbps", m.upload_mbps.evidence, 1)}
                </Text>
                <Text style={s.rowText}>
                  Latency: {formatMetric(m.latency_ms.value, m.latency_ms.count, "ms", m.latency_ms.evidence, 0)}
                </Text>
                <Text style={s.rowText}>
                  LTE RSRP: {formatMetric(m.lte_rsrp_dbm.value, m.lte_rsrp_dbm.count, "dBm", m.lte_rsrp_dbm.evidence, 1)}
                </Text>
                <Text style={s.rowText}>
                  NR SS-RSRP: {formatMetric(m.nr_ss_rsrp_dbm.value, m.nr_ss_rsrp_dbm.count, "dBm", m.nr_ss_rsrp_dbm.evidence, 1)}
                </Text>
              </View>
            );
          })
        )}
      </View>

      <View style={s.card}>
        <Text accessibilityRole="header" style={s.heading}>
          Observed dead-zone cells
        </Text>
        {report.dead_zones.length === 0 ? (
          <Text style={s.body}>No observed dead-zone cells in this report.</Text>
        ) : (
          report.dead_zones.map(dz => (
            <View key={`${dz.cell}-${dz.carrier}-${dz.band}-${dz.context}`} style={s.block}>
              <Text style={s.subheading}>
                {dz.cell} · {dz.carrier}
              </Text>
              <Text style={s.rowText}>
                {BAND_LABELS[dz.band] ?? `Band ${dz.band}`} · {dz.context} · {dz.failure_percent.toFixed(1)}% failure · n={dz.observation_count} · {CONFIDENCE_LABELS[dz.confidence]}
              </Text>
            </View>
          ))
        )}
      </View>

      <View style={s.card}>
        <Text accessibilityRole="header" style={s.heading}>
          Paired carrier comparisons
        </Text>
        {report.carrier_comparisons.length === 0 ? (
          <Text style={s.body}>Select at least two carriers to compare overlapping slices.</Text>
        ) : (
          report.carrier_comparisons.map(cmp => (
            <View
              key={`${cmp.carrier_a}-${cmp.carrier_b}-${cmp.metric}`}
              style={s.block}
            >
              <Text style={s.subheading}>
                {cmp.carrier_a} vs {cmp.carrier_b} · {cmp.metric_name} ({cmp.unit})
              </Text>
              {cmp.comparable ? (
                <>
                  <Text style={s.rowText}>
                    Overlapping visible slices: {cmp.intersection_size} ({cmp.overlapping_cells.join(", ")})
                  </Text>
                  <Text style={s.rowText}>
                    {cmp.carrier_a}: {cmp.carrier_a_value} {cmp.unit} (n={cmp.carrier_a_count}) · {cmp.carrier_b}: {cmp.carrier_b_value} {cmp.unit} (n={cmp.carrier_b_count})
                  </Text>
                  <Text style={s.detail}>
                    Higher-performing on overlap: {cmp.better_carrier ?? "Equal"}
                  </Text>
                </>
              ) : (
                <Text style={s.rowText}>No comparable evidence (0 overlapping visible slices)</Text>
              )}
            </View>
          ))
        )}
      </View>

      {report.peak_comparisons.length > 0 && (
        <View style={s.card}>
          <Text accessibilityRole="header" style={s.heading}>
            Time-of-day comparisons
          </Text>
          {report.peak_comparisons.map(peak => (
            <View
              key={`${peak.cell}-${peak.carrier}-${peak.context}-${peak.metric}`}
              style={s.block}
            >
              <Text style={s.subheading}>
                {peak.cell} · {peak.carrier} · {peak.metric_name} ({peak.unit})
              </Text>
              {peak.bands.map(b => (
                <Text key={b.band} style={s.rowText}>
                  {b.band_label}: {b.value} {peak.unit} (n={b.count}, {CONFIDENCE_LABELS[b.confidence]})
                </Text>
              ))}
              <Text style={s.detail}>
                Best: {BAND_LABELS[peak.best_band] ?? peak.best_band} · Worst: {BAND_LABELS[peak.worst_band] ?? peak.worst_band}
              </Text>
            </View>
          ))}
        </View>
      )}

      <View style={s.card}>
        <Text accessibilityRole="header" style={s.heading}>
          Slice values
        </Text>
        {report.slices.length === 0 ? (
          <Text style={s.body}>No publishable slices above the five-contributor threshold.</Text>
        ) : (
          report.slices.map(slice => (
            <View
              key={`${slice.cell}-${slice.carrier}-${slice.band}-${slice.context}`}
              style={s.block}
            >
              <Text style={s.subheading}>
                {slice.cell} · {slice.carrier} · {BAND_LABELS[slice.band] ?? `Band ${slice.band}`} · {slice.context}
              </Text>
              <Text style={s.rowText}>
                Failure: {formatMetric(slice.metrics.service.value, slice.metrics.service.count, "%", slice.metrics.service.evidence, 1)}
              </Text>
              <Text style={s.rowText}>
                Download: {formatMetric(slice.metrics.download_mbps.value, slice.metrics.download_mbps.count, "Mbps", slice.metrics.download_mbps.evidence, 1)} · Upload: {formatMetric(slice.metrics.upload_mbps.value, slice.metrics.upload_mbps.count, "Mbps", slice.metrics.upload_mbps.evidence, 1)}
              </Text>
              <Text style={s.rowText}>
                Latency: {formatMetric(slice.metrics.latency_ms.value, slice.metrics.latency_ms.count, "ms", slice.metrics.latency_ms.evidence, 0)}
              </Text>
              <Text style={s.rowText}>
                LTE RSRP: {formatMetric(slice.metrics.lte_rsrp_dbm.value, slice.metrics.lte_rsrp_dbm.count, "dBm", slice.metrics.lte_rsrp_dbm.evidence, 1)} · NR SS-RSRP: {formatMetric(slice.metrics.nr_ss_rsrp_dbm.value, slice.metrics.nr_ss_rsrp_dbm.count, "dBm", slice.metrics.nr_ss_rsrp_dbm.evidence, 1)}
              </Text>
            </View>
          ))
        )}
      </View>

      <View style={s.card}>
        <Text accessibilityRole="header" style={s.heading}>
          Limitations and sampling notes
        </Text>
        {report.limitations.map(item => (
          <Text key={item} style={s.detail}>
            • {item}
          </Text>
        ))}
      </View>
    </View>
  );
}

const s = StyleSheet.create({
  container: { gap: 14 },
  card: { backgroundColor: "#FFFFFF", borderRadius: 18, padding: 18, gap: 10, borderWidth: 1, borderColor: "#D6E3DD" },
  heading: { fontSize: 20, fontWeight: "700", color: "#123632" },
  subheading: { fontSize: 16, fontWeight: "700", color: "#123632" },
  body: { fontSize: 16, lineHeight: 23, color: "#35564F" },
  detail: { fontSize: 14, lineHeight: 20, color: "#425C57" },
  rowText: { fontSize: 15, lineHeight: 22, color: "#123632" },
  block: { borderTopWidth: 1, borderColor: "#E4ECE8", paddingTop: 10, gap: 4 },
  button: { backgroundColor: "#005E54", padding: 14, borderRadius: 14, alignItems: "center", minHeight: 48, justifyContent: "center" },
  muted: { opacity: 0.65 },
  buttonLabel: { color: "#FFFFFF", fontSize: 16, fontWeight: "700" },
  notice: { fontSize: 15, color: "#922D25", fontWeight: "600" },
});
