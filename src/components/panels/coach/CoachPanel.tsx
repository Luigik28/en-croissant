import {
  ActionIcon,
  Alert,
  Anchor,
  Badge,
  Button,
  Collapse,
  Divider,
  Group,
  Loader,
  Paper,
  Progress,
  ScrollArea,
  Select,
  Stack,
  Text,
  Tooltip,
  UnstyledButton,
} from "@mantine/core";
import {
  IconAlertCircle,
  IconPlayerStop,
  IconReload,
  IconSettings,
  IconSparkles,
  IconZoomCheck,
} from "@tabler/icons-react";
import { Link } from "@tanstack/react-router";
import { getDefaultStore, useAtom, useAtomValue } from "jotai";
import { useContext, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import ReportModal, { reportSettingsAtom } from "@/components/panels/analysis/ReportModal";
import { useProgress } from "@/hooks/useProgress";
import { activeTabAtom, enginesAtom, sessionsAtom } from "@/state/atoms";
import { ANNOTATION_INFO, type Annotation, isBasicAnnotation } from "@/utils/annotation";
import { getMainLine } from "@/utils/chess";
import { formatScore } from "@/utils/score";
import { getNodeAtPath } from "@/utils/treeReducer";
import CoachSettings from "./CoachSettings";
import { LearnEntry } from "./LearnCard";
import LearnPanel from "./LearnPanel";
import { learnSessionFamily } from "./learn";
import { CATEGORY_INFO, isNewCategory, useMoveCategory } from "./moveCategory";
import {
  aiList,
  type CoachJob,
  cancelJob,
  coachConfigAtom,
  coachErrorMessage,
  coachJobFamily,
  defaultAi,
  type ExplainContext,
  explainGame,
  explainMove,
  failureMessage,
  getCoachText,
  isCancelled,
  needsReport,
  pickEngine,
  resetCancel,
  setDefaultAi,
  userColor,
} from "./coach";

// Scheda "Coach" (fork). Due funzioni:
// - "Spiega questa mossa": Gemma spiega la mossa selezionata; le linee di Stockfish vengono
//   dall'archivio delle analisi, o da una breve analisi di quella posizione se mancano;
// - "Analizza tutta la partita": la stessa analisi del report (se la partita non è ancora
//   analizzata si apre la finestra del report), poi spiegazione delle sole mosse importanti.
// Le spiegazioni finiscono nei commenti delle mosse (salvate nel PGN).
function CoachPanel() {
  const { t } = useTranslation();

  // Stessa lettura della mossa corrente usata dalla scheda Annota.
  const store = useContext(TreeStateContext)!;
  const root = useStore(store, (s) => s.root);
  const position = useStore(store, (s) => s.position);
  const headers = useStore(store, (s) => s.headers);
  const goToMove = useStore(store, (s) => s.goToMove);
  const reportInProgress = useStore(store, (s) => s.report.inProgress);
  const setReportInProgress = useStore(store, (s) => s.setReportInProgress);
  const node = getNodeAtPath(root, position);

  const tab = useAtomValue(activeTabAtom) ?? "";
  const [config, setConfig] = useAtom(coachConfigAtom);
  // L'AI predefinita, scelta con la stellina nella pagina "Intelligenza artificiale" o con il
  // menu in alto in questa scheda (è la stessa impostazione: vale anche per il piano di studi).
  const ai = defaultAi(config);
  const { ais } = aiList(config);
  const engines = useAtomValue(enginesAtom);
  const sessions = useAtomValue(sessionsAtom);
  const [job, setJob] = useAtom(coachJobFamily(tab));
  // «Impara dai tuoi errori»: con una sessione aperta la scheda mostra solo l'esercizio.
  const [learn, setLearn] = useAtom(learnSessionFamily(tab));

  const reportSettings = useAtomValue(reportSettingsAtom);
  const [reportOpen, setReportOpen] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showPrompt, setShowPrompt] = useState(false);
  // Stato della spiegazione della singola mossa (vale solo finché il pannello è aperto).
  const [single, setSingle] = useState<{
    loading: boolean;
    key?: string;
    error?: string;
    prompt?: string;
    elapsedMs?: number;
  }>({ loading: false });

  // Motore e tempo per mossa: quelli del report, letti al momento dell'uso (la finestra del
  // report può averli appena cambiati).
  const engine = pickEngine(engines, reportSettings.engine);
  const user = userColor(headers, sessions);
  function makeCtx(): ExplainContext | null {
    const settings = getDefaultStore().get(reportSettingsAtom);
    const eng = pickEngine(engines, settings.engine);
    if (!eng) return null;
    return { store, config, headers, user, tab, engine: eng, goMode: settings.goMode };
  }
  const jobRunning = job?.running ?? false;
  const positionKey = position.join(",");

  async function explainSelected() {
    const ctx = makeCtx();
    if (!ctx) return;
    const key = positionKey;
    setSingle({ loading: true, key });
    try {
      const res = await explainMove(ctx, position);
      setSingle({ loading: false, key, prompt: res.prompt, elapsedMs: res.elapsedMs });
    } catch (e) {
      setSingle({ loading: false, key, error: failureMessage(e, t) });
    }
  }

  async function explainWholeGame(afterReport = false) {
    const ctx = makeCtx();
    if (!ctx) return;
    if (!afterReport) resetCancel(tab);
    try {
      // Partita non ancora analizzata: prima il report, con le impostazioni scelte nella sua
      // finestra; alla fine (onFinished) si torna qui e si passa alle spiegazioni.
      if (!afterReport && (await needsReport(store))) {
        setReportOpen(true);
        return;
      }
      await explainGame(ctx, afterReport);
    } catch (e) {
      setJob({
        running: false,
        phase: "error",
        done: 0,
        total: 0,
        keyMoves: [],
        error: failureMessage(e, t),
      });
    }
  }

  // Spiegazione salvata nel commento della mossa selezionata.
  const explanation = getCoachText(node.comment);
  const moveNumber = Math.ceil(node.halfMoves / 2);
  const isWhite = node.halfMoves % 2 === 1;
  const annotations = node.annotations.filter((a) => isBasicAnnotation(a));
  const singleHere = single.key === positionKey;
  // Nome del giudizio accanto alla mossa: l'annotazione se c'è (Imprecisione, Errore grave...),
  // altrimenti la categoria come sulla scacchiera (Libro, Migliore...).
  const category = useMoveCategory();
  const annotationBadge = (a: Annotation) => ({
    color: ANNOTATION_INFO[a].color,
    label: t(`Annotate.${ANNOTATION_INFO[a].translationKey}`),
  });
  const categoryBadge = annotations[0]
    ? annotationBadge(annotations[0])
    : !category
      ? null
      : isNewCategory(category)
        ? { color: CATEGORY_INFO[category].color, label: t(CATEGORY_INFO[category].translationKey) }
        : annotationBadge(category);

  if (learn) {
    return (
      <ScrollArea h="100%" offsetScrollbars>
        <Stack p="md" gap="sm">
          <LearnPanel
            session={learn}
            onExit={() => {
              learn.stop();
              setLearn(null);
            }}
          />
        </Stack>
      </ScrollArea>
    );
  }

  return (
    <ScrollArea h="100%" offsetScrollbars>
      {/* La stessa finestra del report: l'analisi di Stockfish è una sola per report e Coach. */}
      <ReportModal
        tab={tab}
        initialFen={root.fen}
        moves={getMainLine(root)}
        reportingMode={reportOpen}
        closeReportingMode={() => setReportOpen(false)}
        setInProgress={(value) => {
          setReportInProgress(value);
          if (value) setJob({ running: true, phase: "engine", done: 0, total: 0, keyMoves: [] });
        }}
        onFinished={(ok) => {
          if (ok && !isCancelled(tab)) {
            explainWholeGame(true);
          } else {
            setJob({
              running: false,
              phase: isCancelled(tab) ? "cancelled" : "error",
              done: 0,
              total: 0,
              keyMoves: [],
              error: isCancelled(tab) ? undefined : t("Coach.ReportFailed"),
            });
          }
        }}
      />
      <Stack p="md" gap="sm">
        {/* Intestazione: AI usata dal Coach (tra quelle salvate) e impostazioni */}
        <Group justify="space-between" wrap="nowrap">
          {ais.length > 0 ? (
            <Tooltip label={t("Coach.AiSelectHint")} openDelay={500} multiline w={260}>
              <Select
                size="xs"
                flex={1}
                aria-label={t("Coach.AiSelect")}
                data={ais.map((a) => ({
                  value: a.id,
                  label: a.model ? `${a.name} · ${a.model}` : a.name,
                }))}
                value={ai?.id ?? null}
                onChange={(id) => id && setConfig((c) => setDefaultAi(c, id))}
                allowDeselect={false}
                // Durante un'analisi l'AI non cambia: il lavoro in corso usa quella di partenza.
                disabled={jobRunning || reportInProgress || single.loading}
              />
            </Tooltip>
          ) : (
            <span />
          )}
          <Tooltip label={t("Coach.Settings.Title")}>
            <ActionIcon variant="subtle" onClick={() => setShowSettings((v) => !v)}>
              <IconSettings size="1rem" />
            </ActionIcon>
          </Tooltip>
        </Group>
        <Collapse expanded={showSettings}>
          <Paper withBorder p="sm">
            <CoachSettings />
          </Paper>
        </Collapse>

        {!engine && (
          <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
            {t("Coach.NoEngine")}
          </Alert>
        )}
        {!ai && (
          <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
            <Anchor component={Link} to="/ai" size="sm">
              {t("Coach.NoAi")}
            </Anchor>
          </Alert>
        )}

        {/* «Impara dai tuoi errori»: compare quando la partita è analizzata */}
        {!jobRunning && <LearnEntry />}

        {/* Mossa selezionata */}
        {!node.san ? (
          <Text c="dimmed">{t("Coach.SelectMove")}</Text>
        ) : (
          <>
            <Group justify="space-between" wrap="nowrap">
              <Group gap="xs" wrap="nowrap">
                <Text fw={600} size="lg">
                  {moveNumber}
                  {isWhite ? ". " : "... "}
                  {node.san}
                  {annotations.map((a) => (
                    <Text span inherit c={ANNOTATION_INFO[a].color} key={a}>
                      {a}
                    </Text>
                  ))}
                </Text>
                {categoryBadge && (
                  <Badge variant="filled" color={categoryBadge.color}>
                    {categoryBadge.label}
                  </Badge>
                )}
              </Group>
              {node.score && <Badge variant="light">{formatScore(node.score.value)}</Badge>}
            </Group>

            {explanation && <Text size="sm">{explanation}</Text>}

            {singleHere && single.loading && (
              <Group gap="xs">
                <Loader size="xs" />
                <Text size="sm" c="dimmed">
                  {t("Coach.Thinking")}
                </Text>
              </Group>
            )}
            {singleHere && single.error && (
              <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
                {single.error}
              </Alert>
            )}

            <Button
              leftSection={explanation ? <IconReload size="1rem" /> : <IconSparkles size="1rem" />}
              variant={explanation ? "default" : "filled"}
              disabled={!engine || !ai || single.loading || jobRunning}
              onClick={explainSelected}
            >
              {explanation ? t("Coach.Regenerate") : t("Coach.ExplainMove")}
            </Button>

            {singleHere && single.prompt && (
              <>
                <Group justify="space-between">
                  <Text size="xs" c="dimmed">
                    {t("Coach.Elapsed", { seconds: ((single.elapsedMs ?? 0) / 1000).toFixed(1) })}
                  </Text>
                  <UnstyledButton onClick={() => setShowPrompt((v) => !v)}>
                    <Text size="xs" c="dimmed" td="underline">
                      {t("Coach.ShowPrompt")}
                    </Text>
                  </UnstyledButton>
                </Group>
                <Collapse expanded={showPrompt}>
                  <Text
                    ff="monospace"
                    size="xs"
                    c="dimmed"
                    style={{ whiteSpace: "pre-wrap", wordBreak: "break-word" }}
                  >
                    {single.prompt}
                  </Text>
                </Collapse>
              </>
            )}
          </>
        )}

        <Divider />

        {/* Partita intera */}
        <Group justify="space-between" wrap="nowrap">
          <Button
            leftSection={<IconZoomCheck size="1rem" />}
            variant="light"
            disabled={
              !engine ||
              !ai ||
              jobRunning ||
              reportInProgress ||
              single.loading ||
              root.children.length === 0
            }
            onClick={() => explainWholeGame()}
          >
            {t("Coach.ExplainGame")}
          </Button>
          {jobRunning && (
            <Tooltip label={t("Common.Cancel")}>
              <ActionIcon variant="default" size="lg" onClick={() => cancelJob(tab)}>
                <IconPlayerStop size="1rem" />
              </ActionIcon>
            </Tooltip>
          )}
        </Group>
        <Text size="xs" c="dimmed">
          {t("Coach.ExplainGameHint")}
        </Text>

        {job && (
          <Stack gap="xs">
            {(job.phase === "engine" || job.phase === "explain") && (
              <JobProgress tab={tab} job={job} />
            )}
            {job.phase === "explain" && job.waitSeconds !== undefined && (
              <Text size="sm" c="yellow">
                {t("Coach.Phase.Waiting", { seconds: job.waitSeconds })}
              </Text>
            )}
            {job.phase === "done" && (
              <Text size="sm" c="dimmed">
                {t("Coach.Phase.Done", { total: job.total })}
              </Text>
            )}
            {job.phase === "cancelled" && (
              <Text size="sm" c="dimmed">
                {t("Coach.Phase.Cancelled")}
              </Text>
            )}
            {job.phase === "error" && (
              <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
                {job.coachError ? coachErrorMessage(job.coachError, t) : job.error}
              </Alert>
            )}

            {/* Elenco delle mosse importanti: clic = vai alla mossa */}
            {job.keyMoves.map((m) => (
              <UnstyledButton key={m.path.length} onClick={() => goToMove(m.path)}>
                <Paper
                  withBorder
                  p="xs"
                  bg={
                    m.path.join(",") === positionKey
                      ? "var(--mantine-color-default-hover)"
                      : undefined
                  }
                >
                  <Group gap="xs" wrap="nowrap" align="flex-start">
                    <Text size="sm" fw={600} style={{ whiteSpace: "nowrap" }}>
                      {m.label}
                      {m.annotation && (
                        <Text
                          span
                          inherit
                          c={
                            isBasicAnnotation(m.annotation)
                              ? ANNOTATION_INFO[m.annotation].color
                              : undefined
                          }
                        >
                          {m.annotation}
                        </Text>
                      )}
                    </Text>
                    <Text size="xs" c={m.error ? "red" : "dimmed"} lineClamp={2}>
                      {m.text ?? (m.error ? t("Coach.MoveFailed") : t("Coach.Pending"))}
                    </Text>
                  </Group>
                </Paper>
              </UnstyledButton>
            ))}
          </Stack>
        )}
      </Stack>
    </ScrollArea>
  );
}

// Avanzamento di "Analizza tutta la partita": l'analisi di Stockfish (lo stesso avanzamento della
// scheda Report, id `report_<scheda>`) e le spiegazioni dell'AI.
function JobProgress({ tab, job }: { tab: string; job: CoachJob }) {
  const { t } = useTranslation();
  const { progress } = useProgress(`report_${tab}`);
  const engineRunning = job.phase === "engine";
  const engineLabel = engineRunning
    ? `${Math.round(progress)}%`
    : job.engineSource === "archive"
      ? t("Coach.Progress.Archive")
      : "100%";
  const aiLabel = engineRunning
    ? t("Coach.Progress.Waiting")
    : t("Coach.Progress.Count", { done: job.done, total: job.total });

  return (
    <Stack gap={4}>
      <Group justify="space-between" wrap="nowrap">
        <Group gap={6} wrap="nowrap">
          {engineRunning && <Loader size={12} />}
          <Text size="xs" c="dimmed">
            {t("Coach.Progress.Engine")}
          </Text>
        </Group>
        <Text size="xs" c="dimmed">
          {engineLabel}
        </Text>
      </Group>
      <Progress value={engineRunning ? progress : 100} size="sm" />
      <Group justify="space-between" wrap="nowrap" mt={4}>
        <Group gap={6} wrap="nowrap">
          {!engineRunning && <Loader size={12} />}
          <Text size="xs" c="dimmed">
            {t("Coach.Progress.Ai")}
          </Text>
        </Group>
        <Text size="xs" c="dimmed">
          {aiLabel}
        </Text>
      </Group>
      <Progress value={job.total ? (job.done / job.total) * 100 : 0} size="sm" color="teal" />
    </Stack>
  );
}

export default CoachPanel;
