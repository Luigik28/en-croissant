import { Alert, Button, Group, Paper, SegmentedControl, Stack, Text } from "@mantine/core";
import { IconSchool } from "@tabler/icons-react";
import { getDefaultStore, useAtomValue, useSetAtom } from "jotai";
import { useContext, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import { reportSettingsAtom } from "@/components/panels/analysis/ReportModal";
import { activeTabAtom, enginesAtom, sessionsAtom } from "@/state/atoms";
import type { TreeStore } from "@/state/store/tree";
import type { LocalEngine } from "@/utils/engines";
import type { TreeNode } from "@/utils/treeReducer";
import { pickEngine, userColor } from "./coach";
import { createLearnSession, findMistakes, type LearnMistake, learnSessionFamily } from "./learn";

// «Impara dai tuoi errori» (fork): il riquadro che compare quando la partita è analizzata (report
// o Coach) e ha errori del giocatore. Il colore è quello dell'account (sezione Utente); se non è
// noto, quello in basso sulla scacchiera; si può cambiare.

type Color = "white" | "black";

/** La partita ha un'analisi: valutazioni o simboli del report sulla linea principale. */
function analyzed(root: TreeNode) {
  let node = root;
  while (node.children.length > 0) {
    node = node.children[0];
    if (node.score || node.annotations.length > 0) return true;
  }
  return false;
}

/** Errori del colore indicato; null finché non sono calcolati o se la partita non è analizzata. */
export function useMistakes(store: TreeStore, color: Color, enabled = true) {
  const root = useStore(store, (s) => s.root);
  const [state, setState] = useState<{ root: TreeNode; color: Color; list: LearnMistake[] }>();
  const ready = enabled && analyzed(root);
  useEffect(() => {
    if (!ready) return;
    let alive = true;
    // Un attimo di attesa: durante il report l'albero cambia di continuo.
    const id = setTimeout(() => {
      findMistakes(root, color)
        .then((list) => alive && setState({ root, color, list }))
        .catch(() => {});
    }, 300);
    return () => {
      alive = false;
      clearTimeout(id);
    };
  }, [root, color, ready]);
  if (!ready || !state || state.color !== color) return null;
  return state.list;
}

/** Il riquadro: numero di errori, scelta del colore e pulsante per iniziare. */
export function LearnCard({
  store,
  defaultColor,
  engine,
  disabled,
  onStart,
}: {
  store: TreeStore;
  defaultColor: Color;
  engine: LocalEngine | undefined;
  disabled?: boolean;
  onStart: (mistakes: LearnMistake[], engine: LocalEngine) => void;
}) {
  const { t } = useTranslation();
  // Colore scelto a mano; torna quello predefinito se cambia (per esempio girando la scacchiera).
  const [picked, setPicked] = useState<{ from: Color; color: Color } | null>(null);
  const color = picked?.from === defaultColor ? picked.color : defaultColor;
  const setColor = (c: Color) => setPicked({ from: defaultColor, color: c });
  const mistakes = useMistakes(store, color, !disabled);
  if (!mistakes) return null;
  const colorName = t(color === "white" ? "Learn.White" : "Learn.Black");

  return (
    <Paper withBorder p="sm">
      <Stack gap={6}>
        <Group justify="space-between" wrap="nowrap">
          <Group gap="xs" wrap="nowrap">
            <IconSchool size="1.1rem" />
            <Text fw={600}>{t("Learn.Title")}</Text>
          </Group>
          <SegmentedControl
            size="xs"
            value={color}
            onChange={(v) => setColor(v as Color)}
            data={[
              { value: "white", label: t("Learn.White") },
              { value: "black", label: t("Learn.Black") },
            ]}
          />
        </Group>
        <Text size="sm">
          {mistakes.length > 0
            ? t("Learn.Count", { count: mistakes.length, color: colorName })
            : t("Learn.None", { color: colorName })}
        </Text>
        {mistakes.length > 0 && (
          <Text size="xs" c="dimmed">
            {t("Learn.Description")}
          </Text>
        )}
        {!engine && (
          <Alert color="yellow" p="xs">
            {t("Coach.NoEngine")}
          </Alert>
        )}
        {mistakes.length > 0 && (
          <Button size="sm" disabled={!engine} onClick={() => engine && onStart(mistakes, engine)}>
            {t("Learn.Start")}
          </Button>
        )}
      </Stack>
    </Paper>
  );
}

/**
 * Il riquadro nella scheda Coach e nel Report del desktop: avvia la sessione della scheda.
 * `onStarted` serve al Report per passare alla scheda Coach, dove si svolge l'esercizio.
 */
export function LearnEntry({ onStarted }: { onStarted?: () => void }) {
  const store = useContext(TreeStateContext)!;
  const tab = useAtomValue(activeTabAtom) ?? "";
  const setSession = useSetAtom(learnSessionFamily(tab));
  const engines = useAtomValue(enginesAtom);
  const sessions = useAtomValue(sessionsAtom);
  const reportSettings = useAtomValue(reportSettingsAtom);
  const headers = useStore(store, (s) => s.headers);
  const reportInProgress = useStore(store, (s) => s.report.inProgress);
  const color =
    userColor(headers, sessions) ?? (headers.orientation === "black" ? "black" : "white");

  return (
    <LearnCard
      store={store}
      defaultColor={color}
      engine={pickEngine(engines, reportSettings.engine)}
      disabled={reportInProgress}
      onStart={(mistakes, engine) => {
        getDefaultStore().get(learnSessionFamily(tab))?.stop();
        const session = createLearnSession(store, mistakes, engine, tab);
        setSession(session);
        session.start();
        onStarted?.();
      }}
    />
  );
}
