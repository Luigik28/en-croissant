import {
  Alert,
  Button,
  Collapse,
  Group,
  NumberInput,
  Progress,
  Select,
  Stack,
  Text,
  UnstyledButton,
} from "@mantine/core";
import {
  IconAlertCircle,
  IconCheck,
  IconChevronDown,
  IconChevronRight,
  IconPlayerPause,
  IconPlayerPlay,
  IconPlayerStop,
} from "@tabler/icons-react";
import type { TFunction } from "i18next";
import { useAtom, useAtomValue } from "jotai";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type StudyGameRef, type StudyJobStatus } from "@/bindings";
import { enginesAtom } from "@/state/atoms";
import type { LocalEngine } from "@/utils/engines";
import { type RunSettings, runSettings, studySettingsAtom } from "./selection";

/** Durata leggibile: "45 s", "12 min", "1 h 05 min". */
export function formatDuration(seconds: number, t: TFunction): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return t("Study.Run.Seconds", { s });
  if (s < 3600) return t("Study.Selection.Minutes", { m: Math.round(s / 60) });
  return t("Study.Selection.Hours", {
    h: Math.floor(s / 3600),
    m: String(Math.round((s % 3600) / 60)).padStart(2, "0"),
  });
}

// Diagnosi, punto 2 (fork): analisi Stockfish in blocco delle partite scelte. Il lavoro gira nel
// backend Rust (più processi in parallelo, due passate, archivio delle analisi, study.db): qui si
// avvia, si mette in pausa o si annulla, e se ne legge lo stato ogni secondo. Continua anche se
// si cambia pagina.
export default function DiagnosisRun({
  games,
  onFinished,
}: {
  /** Partite ancora da analizzare. */
  games: StudyGameRef[];
  /** Chiamata quando un'analisi finisce: il riepilogo aggiorna le partite già analizzate. */
  onFinished: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [settings, setSettings] = useAtom(studySettingsAtom);
  const run = runSettings(settings);
  const setRun = (patch: Partial<RunSettings>) =>
    setSettings((s) => ({ ...s, run: { ...runSettings(s), ...patch } }));
  const engines = useAtomValue(enginesAtom);
  const localEngines = useMemo(
    () => (engines ?? []).filter((e): e is LocalEngine => e.type === "local"),
    [engines],
  );
  const engine = localEngines.find((e) => e.id === run.engine) ?? localEngines[0];
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [status, setStatus] = useState<StudyJobStatus | null>(null);
  const [startError, setStartError] = useState<string | null>(null);

  // Stato del lavoro nel backend, ogni secondo; avvisa una volta quando un'analisi finisce.
  const wasRunning = useRef(false);
  useEffect(() => {
    let alive = true;
    const poll = async () => {
      const s = await commands.studyStatus();
      if (!alive) return;
      setStatus(s);
      if (wasRunning.current && s && !s.running) onFinished();
      wasRunning.current = !!s?.running;
    };
    poll();
    const id = setInterval(poll, 1000);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [onFinished]);

  async function start() {
    if (!engine) return;
    setStartError(null);
    const res = await commands.studyStart({
      engine: engine.path,
      workers: run.workers,
      fastDepth: run.fastDepth,
      deepDepth: run.deepDepth,
      games,
    });
    if (res.status === "error") setStartError(res.error);
    else setStatus(await commands.studyStatus());
  }

  const running = !!status?.running;
  const fmt = (n: number) => n.toLocaleString(i18n.language);
  const percent = status?.positionsTotal ? (status.positionsDone / status.positionsTotal) * 100 : 0;
  const speed =
    status && status.elapsedMs > 0 ? status.positionsAnalyzed / (status.elapsedMs / 1000) : 0;

  return (
    <Stack gap="sm">
      {/* Impostazioni avanzate */}
      <UnstyledButton onClick={() => setShowAdvanced((v) => !v)} w="fit-content">
        <Group gap={4}>
          {showAdvanced ? <IconChevronDown size="1rem" /> : <IconChevronRight size="1rem" />}
          <Text size="sm" c="dimmed">
            {t("Study.Run.Advanced")}
          </Text>
        </Group>
      </UnstyledButton>
      <Collapse expanded={showAdvanced}>
        {/* Etichette su una riga e campi allineati in basso, tutti della stessa altezza. */}
        <Group align="flex-end">
          <Select
            w={200}
            label={t("Common.Engine")}
            allowDeselect={false}
            data={localEngines.map((e) => ({ value: e.id, label: e.name }))}
            value={engine?.id ?? null}
            onChange={(v) => v && setRun({ engine: v })}
            disabled={running}
          />
          <NumberInput
            w={200}
            label={t("Study.Run.Workers")}
            min={1}
            max={8}
            value={run.workers}
            onChange={(v) => setRun({ workers: Math.min(8, Math.max(1, Number(v) || 1)) })}
            disabled={running}
          />
          <NumberInput
            w={200}
            label={t("Study.Run.FastDepth")}
            min={6}
            max={16}
            value={run.fastDepth}
            onChange={(v) => setRun({ fastDepth: Math.min(16, Math.max(6, Number(v) || 10)) })}
            disabled={running}
          />
          <NumberInput
            w={200}
            label={t("Study.Run.DeepDepth")}
            min={run.fastDepth}
            max={26}
            value={run.deepDepth}
            onChange={(v) =>
              setRun({ deepDepth: Math.min(26, Math.max(run.fastDepth, Number(v) || 18)) })
            }
            disabled={running}
          />
        </Group>
        <Text size="xs" c="dimmed" mt={6}>
          {t("Study.Run.WorkersHint")}
        </Text>
      </Collapse>

      {!engine && (
        <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
          {t("Coach.NoEngine")}
        </Alert>
      )}
      {startError && (
        <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
          {startError}
        </Alert>
      )}

      {/* Avvio, oppure avanzamento con pausa e annullo */}
      {!running ? (
        <Group>
          <Button
            leftSection={<IconPlayerPlay size="1rem" />}
            disabled={!engine || games.length === 0}
            onClick={start}
          >
            {t("Study.Run.Start", { n: fmt(games.length) })}
          </Button>
          {games.length === 0 && (
            <Text size="sm" c="dimmed">
              {t("Study.Run.NothingToDo")}
            </Text>
          )}
        </Group>
      ) : (
        <Stack gap={6}>
          <Progress value={percent} size="lg" striped animated={!status.paused} />
          <Group justify="space-between">
            <Text size="sm">
              {t("Study.Run.Games", {
                done: fmt(status.gamesDone),
                total: fmt(status.gamesTotal),
              })}
              {status.paused ? ` · ${t("Study.Run.Paused")}` : ""}
            </Text>
            <Group gap="xs">
              <Button
                size="xs"
                variant="default"
                leftSection={
                  status.paused ? (
                    <IconPlayerPlay size="0.9rem" />
                  ) : (
                    <IconPlayerPause size="0.9rem" />
                  )
                }
                onClick={() => commands.studyPause(!status.paused)}
              >
                {status.paused ? t("Study.Run.Resume") : t("Study.Run.Pause")}
              </Button>
              <Button
                size="xs"
                color="red"
                variant="light"
                leftSection={<IconPlayerStop size="0.9rem" />}
                onClick={() => commands.studyCancel()}
              >
                {t("Common.Cancel")}
              </Button>
            </Group>
          </Group>
          <Text size="sm" c="dimmed">
            {t("Study.Run.Positions", {
              n: fmt(status.positionsAnalyzed),
              speed: fmt(Math.round(speed)),
            })}
          </Text>
          <Text size="sm" c="dimmed">
            {t("Study.Run.Time", { elapsed: formatDuration(status.elapsedMs / 1000, t) })}
            {status.etaMs != null &&
              ` · ${t("Study.Run.Remaining", { time: formatDuration(status.etaMs / 1000, t) })}`}
          </Text>
        </Stack>
      )}

      {/* Esito dell'ultima analisi */}
      {status && !running && (status.finished || status.cancelled) && (
        <Alert
          color={status.cancelled ? "gray" : "teal"}
          icon={status.cancelled ? <IconPlayerStop size="1rem" /> : <IconCheck size="1rem" />}
        >
          {t(status.cancelled ? "Study.Run.Cancelled" : "Study.Run.Done", {
            n: fmt(status.gamesDone),
            time: formatDuration(status.elapsedMs / 1000, t),
          })}
          {status.gamesSkipped > 0 && ` ${t("Study.Run.Skipped", { n: fmt(status.gamesSkipped) })}`}
          {status.gamesFailed > 0 && ` ${t("Study.Run.Failed", { n: fmt(status.gamesFailed) })}`}
        </Alert>
      )}
      {status?.lastError && running && (
        <Text size="xs" c="red">
          {status.lastError}
        </Text>
      )}
    </Stack>
  );
}
