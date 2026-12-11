// Fork (sezione web): barra di valutazione. Sul telefono orizzontale sopra la scacchiera (non
// toglie larghezza ai pezzi), sul PC verticale accanto, come sul desktop. La parte chiara è il
// Bianco; il lato di chi guarda (in basso o a sinistra) segue l'orientamento della scacchiera.
import { Box, Loader, Text } from "@mantine/core";
import type { ScoreValue } from "@/bindings";
import { formatScore, getWinChance } from "@/utils/score";

export type GaugeValue =
  | { kind: "score"; score: ScoreValue }
  /** Partita finita sulla scacchiera: matto (vince `winner`) o patta. */
  | { kind: "over"; winner: "white" | "black" | null };

/** Percentuale del Bianco (0-100) ed etichetta. */
function gauge(value: GaugeValue): { white: number; label: string } {
  if (value.kind === "over") {
    if (!value.winner) return { white: 50, label: "½" };
    return { white: value.winner === "white" ? 100 : 0, label: "#" };
  }
  const s = value.score;
  const white = s.type === "cp" ? getWinChance(s.value) : s.value > 0 ? 100 : s.value < 0 ? 0 : 50;
  return { white, label: formatScore(s, 1) };
}

export default function EvalGauge({
  value,
  loading,
  orientation,
  vertical,
}: {
  value: GaugeValue | null;
  loading: boolean;
  orientation: "white" | "black";
  vertical: boolean;
}) {
  const g = value ? gauge(value) : null;
  const white = g?.white ?? 50;
  const whiteAhead = white >= 50;
  // Il Bianco parte dal lato di chi guarda se la scacchiera è dal lato del Bianco.
  const whiteFirst = orientation === "white";
  const thickness = vertical ? 22 : 18;

  const label = (
    <Text
      fz={10}
      fw={700}
      lh={1}
      c={whiteAhead ? "dark.8" : "gray.2"}
      style={{
        position: "absolute",
        zIndex: 1,
        ...(vertical
          ? {
              left: 0,
              right: 0,
              textAlign: "center",
              // Etichetta all'estremità di chi è avanti.
              ...(whiteAhead === whiteFirst ? { bottom: 4 } : { top: 4 }),
            }
          : {
              top: "50%",
              transform: "translateY(-50%)",
              ...(whiteAhead === whiteFirst ? { left: 6 } : { right: 6 }),
            }),
      }}
    >
      {g ? g.label.replace(/^[+-]/, "") : ""}
    </Text>
  );

  // Riempimento del Bianco: dal basso (verticale) o da sinistra (orizzontale) se tocca a chi
  // guarda, altrimenti dall'altro lato.
  const fill = {
    position: "absolute" as const,
    background: "var(--mantine-color-gray-2)",
    transition: "all 0.25s ease",
    ...(vertical
      ? { left: 0, right: 0, height: `${white}%`, ...(whiteFirst ? { bottom: 0 } : { top: 0 }) }
      : { top: 0, bottom: 0, width: `${white}%`, ...(whiteFirst ? { left: 0 } : { right: 0 }) }),
  };

  return (
    <Box
      style={{
        position: "relative",
        flex: "none",
        overflow: "hidden",
        borderRadius: 4,
        background: "var(--mantine-color-dark-4)",
        ...(vertical
          ? { width: thickness, alignSelf: "stretch" }
          : { height: thickness, width: "100%" }),
      }}
    >
      <div style={fill} />
      {label}
      {loading && (
        <Loader
          size={10}
          color="gray"
          style={{
            position: "absolute",
            zIndex: 1,
            ...(vertical
              ? { left: "50%", top: "50%", transform: "translate(-50%, -50%)" }
              : { left: "50%", top: "50%", transform: "translate(-50%, -50%)" }),
          }}
        />
      )}
      {/* Riga di metà, come sul desktop */}
      <div
        style={{
          position: "absolute",
          background: "rgba(128,128,128,0.6)",
          ...(vertical
            ? { left: 0, right: 0, top: "50%", height: 1 }
            : { top: 0, bottom: 0, left: "50%", width: 1 }),
        }}
      />
    </Box>
  );
}
