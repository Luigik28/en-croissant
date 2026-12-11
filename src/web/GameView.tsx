// Fork (sezione web): partita aperta. Riusa il Coach del desktop (coach.ts) sulla stessa partita
// in memoria (store dell'albero delle mosse) e salva ogni risultato nel database della partita,
// come il salvataggio di una partita aperta da un database sul desktop.
import {
  ActionIcon,
  Alert,
  Badge,
  Box,
  Button,
  Card,
  Container,
  Group,
  Loader,
  Progress,
  Stack,
  Text,
  UnstyledButton,
} from "@mantine/core";
import { useMediaQuery } from "@mantine/hooks";
import {
  IconArrowLeft,
  IconArrowsUpDown,
  IconChevronLeft,
  IconChevronRight,
  IconChevronsLeft,
  IconChevronsRight,
} from "@tabler/icons-react";
import type { NormalMove } from "chessops";
import { makeSan } from "chessops/san";
import { useAtomValue } from "jotai";
import { useContext, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { commands, type ScoreValue } from "@/bindings";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import { reportSettingsAtom } from "@/components/panels/analysis/ReportModal";
import {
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
  userColor,
} from "@/components/panels/coach/coach";
import { LearnCard } from "@/components/panels/coach/LearnCard";
import LearnPanel from "@/components/panels/coach/LearnPanel";
import {
  createLearnSession,
  type LearnMistake,
  type LearnSession,
} from "@/components/panels/coach/learn";
import {
  bestArrow,
  categoryStyle,
  type MoveReview,
  scoreCategory,
  useMoveReview,
} from "@/components/panels/coach/moveCategory";
import { sessionsAtom } from "@/state/atoms";
import { createTreeStore, type TreeStore } from "@/state/store/tree";
import { ANNOTATION_INFO, isBasicAnnotation } from "@/utils/annotation";
import { getMainLine, getPGN, parsePGN } from "@/utils/chess";
import { positionFromFen } from "@/utils/chessops";
import type { LocalEngine } from "@/utils/engines";
import { formatScore } from "@/utils/score";
import { type GameHeaders, getNodeAtPath, type TreeNode } from "@/utils/treeReducer";
import { useEngineEvals, requestEvals } from "./engineEval";
import EvalGauge, { type GaugeValue } from "./EvalGauge";
import MoveList, { VariationLine } from "./MoveList";
import type { SharedState } from "./shared";
import { usePolling } from "./usePolling";
import WebBoard from "./WebBoard";
import type { OpenGame } from "./WebApp";

export default function GameView({
  open,
  shared,
  onBack,
}: {
  open: OpenGame;
  shared: SharedState;
  onBack: () => void;
}) {
  const sessions = useAtomValue(sessionsAtom);
  const [store, setStore] = useState<TreeStore | null>(null);
  const [orientation, setOrientation] = useState<"white" | "black">("white");
  const [error, setError] = useState<string | null>(null);

  // La partita dal database, come quando la si apre in una scheda del desktop (createTab).
  useEffect(() => {
    let alive = true;
    const headers: GameHeaders = open.game;
    parsePGN(open.game.moves, open.game.fen)
      .then((tree) => {
        if (!alive) return;
        tree.headers = {
          ...tree.headers,
          ...headers,
          other: { ...tree.headers.other, ...headers.other },
        };
        setOrientation(userColor(tree.headers, sessions) === "black" ? "black" : "white");
        setStore(createTreeStore(undefined, tree));
      })
      .catch((e) => setError(String(e)));
    return () => {
      alive = false;
    };
  }, [open, sessions]);

  return (
    <Container size="xl" px="xs" py="xs">
      <Group gap="xs" mb="xs" wrap="nowrap">
        <ActionIcon variant="subtle" size="lg" onClick={onBack} aria-label="back">
          <IconArrowLeft />
        </ActionIcon>
        <Text fw={600} truncate>
          {open.game.white} – {open.game.black}
        </Text>
        <Text size="sm" c="dimmed" style={{ flex: "none" }}>
          {open.game.result}
        </Text>
      </Group>
      {error && <Alert color="red">{error}</Alert>}
      {store ? (
        <GameLayout
          store={store}
          open={open}
          shared={shared}
          orientation={orientation}
          onFlip={() => setOrientation((o) => (o === "white" ? "black" : "white"))}
        />
      ) : (
        !error && <Loader mx="auto" display="block" />
      )}
    </Container>
  );
}

function GameLayout({
  store,
  open,
  shared,
  orientation,
  onFlip,
}: {
  store: TreeStore;
  open: OpenGame;
  shared: SharedState;
  orientation: "white" | "black";
  onFlip: () => void;
}) {
  // Mosse provate spostando i pezzi: una copia della partita che non si salva mai.
  const [explore, setExplore] = useState<TreeStore | null>(null);
  // «Impara dai tuoi errori»: anche questa lavora su una copia della partita (nella sessione).
  const [learn, setLearn] = useState<LearnSession | null>(null);
  const reportSettings = useAtomValue(reportSettingsAtom);
  const engine = pickEngine(shared.engines, reportSettings.engine);

  function startLearn(mistakes: LearnMistake[], eng: LocalEngine) {
    learn?.stop();
    const session = createLearnSession(
      store,
      mistakes,
      eng,
      `web_${open.source.site}_${open.game.id}`,
    );
    setExplore(null);
    setLearn(session);
    session.start();
  }

  function exitLearn() {
    learn?.stop();
    setLearn(null);
  }

  function handleMove(move: NormalMove) {
    if (learn) {
      if (learn.getState().phase !== "solve") return;
      learn.store.getState().makeMove({ payload: move, changeHeaders: false });
      void learn.attempted();
      return;
    }
    if (explore) {
      explore.getState().makeMove({ payload: move, changeHeaders: false });
      return;
    }
    const game = store.getState();
    const node = game.currentNode();
    const [pos] = positionFromFen(node.fen);
    if (!pos) return;
    // La mossa della partita (o di una sua variante): ci si va e basta.
    const san = makeSan(pos, move);
    const i = node.children.findIndex((c) => c.san === san);
    if (i !== -1) {
      game.goToMove([...game.position, i]);
      return;
    }
    // L'albero è condiviso con la partita ma non viene mai modificato (immer ne fa una copia).
    const copy = createTreeStore(undefined, {
      root: game.root,
      headers: game.headers,
      position: [...game.position],
      dirty: false,
      report: game.report,
    });
    copy.getState().makeMove({ payload: move, changeHeaders: false });
    setExplore(copy);
  }

  return (
    <TreeStateContext.Provider value={learn?.store ?? explore ?? store}>
      <GameScreen
        store={store}
        open={open}
        shared={shared}
        engine={engine}
        orientation={orientation}
        onFlip={onFlip}
        exploring={!!explore}
        onMove={handleMove}
        onExitExplore={() => setExplore(null)}
        learn={learn}
        onStartLearn={startLearn}
        onExitLearn={exitLearn}
      />
    </TreeStateContext.Provider>
  );
}

/**
 * Categoria, freccia della mossa migliore e valutazione della posizione sulla scacchiera.
 * Prima i dati della partita (valutazioni del PGN, archivio delle analisi); quello che manca lo
 * calcola Stockfish sul Mac: la posizione (barra) e, sulle mosse sbagliate senza la mossa migliore
 * nell'archivio, la posizione prima della mossa (freccia).
 */
function useBoardInfo(engine: LocalEngine | undefined, learning: boolean) {
  const store = useContext(TreeStateContext)!;
  const root = useStore(store, (s) => s.root);
  const position = useStore(store, (s) => s.position);
  const archive = useMoveReview();
  const evals = useEngineEvals();

  const node = getNodeAtPath(root, position);
  const parent = position.length > 0 ? getNodeAtPath(root, position.slice(0, -1)) : null;
  const nodeEval = evals.get(node.fen);
  const parentEval = evals.get(parent?.fen);
  const nodeScore = node.score?.value ?? nodeEval?.score ?? null;
  const parentScore = parent ? (parent.score?.value ?? parentEval?.score ?? null) : null;
  const [pos] = positionFromFen(node.fen);
  const over = !!pos?.isEnd();

  const annotation = node.annotations.find((a) => isBasicAnnotation(a));
  let category = archive.category;
  if (!category && parent && node.move) {
    const withScore = (n: TreeNode, v: ScoreValue | null): TreeNode => ({
      ...n,
      score: v ? { value: v, wdl: null } : null,
    });
    category = scoreCategory(
      withScore(parent, parentScore),
      withScore(node, nodeScore),
      parentEval?.line[0],
    );
  }
  const mistake = MISTAKES.includes(annotation ?? category ?? "");
  // Durante «Impara dai tuoi errori» la freccia rivelerebbe la soluzione.
  const best = learning
    ? null
    : (archive.best ??
      (mistake && parent && parentEval
        ? bestArrow(parent.fen, parentEval.line[0], node.san)
        : null));

  // Posizioni da chiedere a Stockfish: prima quella sulla scacchiera.
  const wanted: string[] = [];
  if (!learning && !node.score && !over && !nodeEval) wanted.push(node.fen);
  if (
    !learning &&
    parent &&
    node.move &&
    !archive.best &&
    !parentEval &&
    (mistake || (!annotation && !category))
  ) {
    wanted.push(parent.fen);
  }
  const key = wanted.join("|");
  useEffect(() => {
    if (!engine || !key) return;
    // Un attimo di attesa: scorrendo le mosse in fretta non si calcolano quelle saltate.
    const id = setTimeout(() => requestEvals(engine, key.split("|")), 250);
    return () => clearTimeout(id);
  }, [engine, key]);

  let gauge: GaugeValue | null = null;
  if (pos?.isCheckmate())
    gauge = { kind: "over", winner: pos.turn === "white" ? "black" : "white" };
  else if (over) gauge = { kind: "over", winner: null };
  else if (nodeScore) gauge = { kind: "score", score: nodeScore };

  return {
    node,
    review: { category, best } as MoveReview,
    score: nodeScore,
    gauge,
    loading: !!engine && wanted.includes(node.fen),
    /** Linea migliore di Stockfish dalla posizione sulla scacchiera (se calcolata). */
    line: nodeEval?.line ?? [],
  };
}

function GameScreen({
  store,
  open,
  shared,
  engine,
  orientation,
  onFlip,
  exploring,
  onMove,
  onExitExplore,
  learn,
  onStartLearn,
  onExitLearn,
}: {
  store: TreeStore;
  open: OpenGame;
  shared: SharedState;
  engine: LocalEngine | undefined;
  orientation: "white" | "black";
  onFlip: () => void;
  exploring: boolean;
  onMove: (move: NormalMove) => void;
  onExitExplore: () => void;
  learn: LearnSession | null;
  onStartLearn: (mistakes: LearnMistake[], engine: LocalEngine) => void;
  onExitLearn: () => void;
}) {
  const wide = useMediaQuery("(min-width: 900px)");
  // Una sola volta per scacchiera, barra e Coach.
  const info = useBoardInfo(engine, !!learn);
  // Durante l'esercizio i pezzi si muovono solo quando si aspetta un tentativo.
  const learnPhase = useSyncExternalStore(
    learn?.subscribe ?? noSubscribe,
    () => learn?.getState().phase ?? null,
  );
  const movable = !learn || learnPhase === "solve";
  const headers = useStore(store, (s) => s.headers);
  const top = orientation === "white" ? "black" : "white";

  const player = (color: "white" | "black") => (
    <Text size="sm" fw={500} truncate>
      {color === "white" ? headers.white : headers.black}
      {(color === "white" ? headers.white_elo : headers.black_elo)
        ? ` (${color === "white" ? headers.white_elo : headers.black_elo})`
        : ""}
    </Text>
  );
  const gauge = (
    <EvalGauge
      value={info.gauge}
      loading={info.loading}
      orientation={orientation}
      vertical={!!wide}
    />
  );

  const board = (
    <Stack
      gap={4}
      style={{ width: "100%", maxWidth: wide ? "min(100%, calc(100vh - 150px))" : undefined }}
    >
      {player(top)}
      {wide ? (
        <Group gap={6} wrap="nowrap" align="stretch">
          {gauge}
          <Box style={{ flex: 1, minWidth: 0 }}>
            <WebBoard
              orientation={orientation}
              review={info.review}
              onMove={onMove}
              movable={movable}
            />
          </Box>
        </Group>
      ) : (
        <>
          {gauge}
          <WebBoard
            orientation={orientation}
            review={info.review}
            onMove={onMove}
            movable={movable}
          />
        </>
      )}
      {player(orientation)}
      {/* Durante l'esercizio la scacchiera resta sulla posizione dell'errore. */}
      {!learn && <NavBar onFlip={onFlip} />}
    </Stack>
  );
  const side = (
    <Stack gap="sm">
      {learn ? (
        <LearnPanel session={learn} onExit={onExitLearn} />
      ) : exploring ? (
        <ExploreBox info={info} onExit={onExitExplore} />
      ) : (
        <>
          <CoachBox
            store={store}
            open={open}
            shared={shared}
            review={info.review}
            score={info.score}
          />
          <LearnCard
            store={store}
            defaultColor={orientation}
            engine={engine}
            onStart={onStartLearn}
          />
        </>
      )}
      <Card withBorder padding="xs">
        <MoveList />
        <VariationBox />
      </Card>
      {!exploring && !learn && <ExplainedMoves />}
    </Stack>
  );

  return wide ? (
    <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) 400px", gap: 16 }}>
      <Group justify="center" align="flex-start">
        {board}
      </Group>
      {side}
    </div>
  ) : (
    <Stack gap="sm">
      {board}
      {side}
    </Stack>
  );
}

const noSubscribe = () => () => {};

/** Variante sotto l'elenco delle mosse, separata da una riga. */
function VariationBox() {
  const store = useContext(TreeStateContext)!;
  const offMainline = useStore(store, (s) => s.position.some((i) => i !== 0));
  if (!offMainline) return null;
  return (
    <Box mt={6} pt={6} style={{ borderTop: "1px solid var(--mantine-color-dark-4)" }}>
      <VariationLine />
    </Box>
  );
}

/** Mosse in SAN con i numeri, a partire dalla posizione `fen`. */
function numberedLine(fen: string, sans: string[]): string {
  const parts = fen.split(" ");
  let moveNo = Number(parts[5]) || 1;
  let white = parts[1] !== "b";
  const out: string[] = [];
  sans.forEach((san, i) => {
    if (white) out.push(`${moveNo}. ${san}`);
    else out.push(i === 0 ? `${moveNo}... ${san}` : san);
    if (!white) moveNo++;
    white = !white;
  });
  return out.join(" ");
}

/** Al posto del Coach mentre si provano mosse: valutazione, linea migliore e ritorno. */
function ExploreBox({
  info,
  onExit,
}: {
  info: ReturnType<typeof useBoardInfo>;
  onExit: () => void;
}) {
  const { t } = useTranslation();
  const { node, review } = info;
  const judge = node.move ? judgement(node, review, t) : null;
  const moveLabel = node.move
    ? `${Math.ceil(node.halfMoves / 2)}${node.halfMoves % 2 === 1 ? "." : "..."} ${node.san}`
    : null;
  return (
    <Card withBorder padding="sm">
      <Stack gap="xs">
        <Group justify="space-between" wrap="nowrap">
          <Group gap="xs">
            <Text fw={600}>{moveLabel ?? t("Web.StartPosition")}</Text>
            {judge && (
              <Badge color={judge.color} variant="filled">
                {judge.label}
              </Badge>
            )}
          </Group>
          {info.score && (
            <Text size="sm" c="dimmed" ff="monospace">
              {formatScore(info.score)}
            </Text>
          )}
        </Group>
        <Text size="xs" c="dimmed">
          {t("Web.Explore.Note")}
        </Text>
        {info.line.length > 0 ? (
          <Text size="sm">
            <Text span c="dimmed" size="sm">
              {t("Web.Explore.Best")}{" "}
            </Text>
            {numberedLine(node.fen, info.line)}
          </Text>
        ) : (
          info.loading && (
            <Group gap="xs">
              <Loader size="xs" />
              <Text size="sm" c="dimmed">
                {t("Web.Explore.Thinking")}
              </Text>
            </Group>
          )
        )}
        <Button variant="light" size="sm" onClick={onExit}>
          {t("Web.Explore.Back")}
        </Button>
      </Stack>
    </Card>
  );
}

function NavBar({ onFlip }: { onFlip: () => void }) {
  const store = useContext(TreeStateContext)!;
  const goToStart = useStore(store, (s) => s.goToStart);
  const goToPrevious = useStore(store, (s) => s.goToPrevious);
  const goToNext = useStore(store, (s) => s.goToNext);
  const goToEnd = useStore(store, (s) => s.goToEnd);

  // Frecce della tastiera sul PC.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft") goToPrevious();
      else if (e.key === "ArrowRight") goToNext();
      else if (e.key === "Home") goToStart();
      else if (e.key === "End") goToEnd();
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [goToStart, goToPrevious, goToNext, goToEnd]);

  const button = (icon: React.ReactNode, onClick: () => void, label: string) => (
    <ActionIcon
      variant="default"
      size="xl"
      onClick={onClick}
      aria-label={label}
      style={{ flex: 1 }}
    >
      {icon}
    </ActionIcon>
  );
  return (
    <Group gap={6} wrap="nowrap" mt={4}>
      {button(<IconChevronsLeft />, goToStart, "start")}
      {button(<IconChevronLeft />, goToPrevious, "previous")}
      {button(<IconChevronRight />, goToNext, "next")}
      {button(<IconChevronsRight />, goToEnd, "end")}
      {button(<IconArrowsUpDown size="1.2rem" />, onFlip, "flip")}
    </Group>
  );
}

const MISTAKES: readonly string[] = ["?!", "?", "??"];

/** Giudizio della mossa: il simbolo del report se c'è, altrimenti la categoria (come nel Coach). */
function judgement(node: TreeNode, review: MoveReview, t: (k: string) => string) {
  const annotation = node.annotations.find((a) => isBasicAnnotation(a));
  if (annotation) {
    const info = ANNOTATION_INFO[annotation];
    return { color: info.color ?? "gray", label: t(`Annotate.${info.translationKey}`) };
  }
  if (!review.category) return null;
  const style = categoryStyle(review.category);
  return { color: style.color, label: t(style.translationKey) };
}

function CoachBox({
  store,
  open,
  shared,
  review,
  score,
}: {
  store: TreeStore;
  open: OpenGame;
  shared: SharedState;
  review: MoveReview;
  /** Valutazione della posizione (della partita o calcolata da Stockfish). */
  score: ScoreValue | null;
}) {
  const { t } = useTranslation();
  const config = useAtomValue(coachConfigAtom);
  const reportSettings = useAtomValue(reportSettingsAtom);
  const sessions = useAtomValue(sessionsAtom);
  const root = useStore(store, (s) => s.root);
  const position = useStore(store, (s) => s.position);
  const node = getNodeAtPath(root, position);
  const tab = `web_${open.source.site}_${open.game.id}`;
  const job = useAtomValue(coachJobFamily(tab));

  const ai = defaultAi(config);
  const engine = pickEngine(shared.engines, reportSettings.engine);
  const [single, setSingle] = useState<{ loading: boolean; key: string; error?: string } | null>(
    null,
  );
  const [phase, setPhase] = useState<"idle" | "engine" | "explain">("idle");
  const [gameError, setGameError] = useState<string | null>(null);
  const [saved, setSaved] = useState<{ ok: boolean; error?: string } | null>(null);
  const reportProgress = usePolling(
    async () => (await commands.getProgress(`report_${tab}`))?.progress ?? 0,
    phase === "engine",
    700,
  );

  const key = position.join(",");
  const busy = phase !== "idle" || !!single?.loading;

  function context(): ExplainContext | null {
    if (!engine) return null;
    const headers = store.getState().headers;
    return {
      store,
      config,
      headers,
      user: userColor(headers, sessions),
      tab,
      engine,
      goMode: reportSettings.goMode,
    };
  }

  /** Scrive la partita (valutazioni, simboli, spiegazioni) nel suo database. */
  async function save() {
    const state = store.getState();
    const pgn = `${getPGN(state.root, {
      headers: state.headers,
      comments: true,
      extraMarkups: true,
      glyphs: true,
      variations: true,
    })}\n\n`;
    const res = await commands.writeDbGame(open.source.file, open.game.id, pgn);
    if (res.status === "error") {
      setSaved({ ok: false, error: res.error });
    } else {
      state.save();
      setSaved({ ok: true });
    }
  }

  async function explainCurrent() {
    const ctx = context();
    if (!ctx) return;
    setSingle({ loading: true, key });
    try {
      await explainMove(ctx, position);
      setSingle({ loading: false, key });
      await save();
    } catch (e) {
      setSingle({ loading: false, key, error: failureMessage(e, t) });
    }
  }

  /** Come "Analizza tutta la partita" del Coach: Stockfish se serve, poi le spiegazioni. */
  async function analyzeGame() {
    const ctx = context();
    if (!ctx || !engine) return;
    resetCancel(tab);
    setGameError(null);
    let afterReport = false;
    try {
      if (await needsReport(store)) {
        setPhase("engine");
        const start = store.getState().root;
        const uciOptions = (engine.settings ?? []).map((s) => ({
          ...s,
          value: s.value?.toString() ?? "",
        }));
        const res = await commands.analyzeGame(
          `report_${tab}`,
          engine.path,
          reportSettings.goMode,
          {
            annotateNovelties: false,
            fen: start.fen,
            referenceDb: null,
            reversed: reportSettings.reversed,
            moves: getMainLine(start),
          },
          uciOptions,
        );
        if (isCancelled(tab)) return;
        if (res.status === "error") throw new Error(t("Coach.ReportFailed"));
        store.getState().addAnalysis(res.data, { showVariations: reportSettings.variations });
        afterReport = true;
        await save();
      }
      setPhase("explain");
      await explainGame(ctx, afterReport);
      await save();
    } catch (e) {
      setGameError(failureMessage(e, t));
    } finally {
      setPhase("idle");
    }
  }

  function cancel() {
    cancelJob(tab);
    commands.cancelAnalysis(`report_${tab}`);
  }

  const text = getCoachText(node.comment);
  const judge = node.move ? judgement(node, review, t) : null;
  const moveLabel = node.move
    ? `${Math.ceil(node.halfMoves / 2)}${node.halfMoves % 2 === 1 ? "." : "..."} ${node.san}`
    : null;
  const singleHere = single?.key === key ? single : null;

  return (
    <Card withBorder padding="sm">
      <Stack gap="xs">
        {!ai && <Alert color="yellow">{t("Coach.NoAi")}</Alert>}
        {!engine && <Alert color="yellow">{t("Coach.NoEngine")}</Alert>}

        <Group justify="space-between" wrap="nowrap">
          <Group gap="xs">
            <Text fw={600}>{moveLabel ?? t("Web.StartPosition")}</Text>
            {judge && (
              <Badge color={judge.color} variant="filled">
                {judge.label}
              </Badge>
            )}
          </Group>
          {score && (
            <Text size="sm" c="dimmed" ff="monospace">
              {formatScore(score)}
            </Text>
          )}
        </Group>

        {singleHere?.loading ? (
          <Group gap="xs">
            <Loader size="xs" />
            <Text size="sm" c="dimmed">
              {t("Web.Explaining")}
            </Text>
          </Group>
        ) : text ? (
          <Text size="sm" style={{ whiteSpace: "pre-wrap" }}>
            {text}
          </Text>
        ) : null}
        {singleHere?.error && (
          <Text size="sm" c="red">
            {singleHere.error}
          </Text>
        )}
        {node.move && (
          <Button
            variant="light"
            size="sm"
            disabled={busy || !ai || !engine}
            onClick={explainCurrent}
          >
            {text ? t("Coach.Regenerate") : t("Coach.ExplainMove")}
          </Button>
        )}

        <GameAnalysis
          phase={phase}
          job={job}
          reportProgress={reportProgress}
          disabled={busy || !ai || !engine}
          error={gameError}
          onStart={analyzeGame}
          onCancel={cancel}
        />

        <Text size="xs" c="dimmed">
          {ai ? t("Web.UsingAi", { name: ai.name }) : ""}
          {saved?.ok ? ` · ${t("Web.Saved")}` : ""}
        </Text>
        {saved && !saved.ok && (
          <Text size="xs" c="red">
            {t("Web.SaveFailed", { error: saved.error })}
          </Text>
        )}
      </Stack>
    </Card>
  );
}

function GameAnalysis({
  phase,
  job,
  reportProgress,
  disabled,
  error,
  onStart,
  onCancel,
}: {
  phase: "idle" | "engine" | "explain";
  job: CoachJob | null;
  reportProgress: number | null;
  disabled: boolean;
  error: string | null;
  onStart: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const running = phase !== "idle";
  return (
    <Stack gap={6} pt="xs" style={{ borderTop: "1px solid var(--mantine-color-dark-4)" }}>
      {phase === "engine" && (
        <>
          <Text size="xs" c="dimmed">
            {t("Coach.Progress.Engine")}
          </Text>
          <Progress value={reportProgress ?? 0} striped animated />
        </>
      )}
      {phase === "explain" && job && (
        <>
          <Text size="xs" c="dimmed">
            {t("Coach.Progress.Ai")} ·{" "}
            {t("Coach.Progress.Count", { done: job.done, total: job.total })}
          </Text>
          <Progress value={job.total ? (job.done / job.total) * 100 : 0} striped animated />
          {job.waitSeconds != null && (
            <Text size="xs" c="dimmed">
              {t("Coach.Phase.Waiting", { seconds: job.waitSeconds })}
            </Text>
          )}
        </>
      )}
      {!running && job?.phase === "done" && (
        <Text size="xs" c="dimmed">
          {t("Coach.Phase.Done", { total: job.total })}
        </Text>
      )}
      {!running && job?.phase === "cancelled" && (
        <Text size="xs" c="dimmed">
          {t("Coach.Phase.Cancelled")}
        </Text>
      )}
      {!running && job?.phase === "error" && (
        <Text size="xs" c="red">
          {job.coachError ? coachErrorMessage(job.coachError, t) : job.error}
        </Text>
      )}
      {error && (
        <Text size="xs" c="red">
          {error}
        </Text>
      )}
      {running ? (
        <Button size="sm" variant="light" color="red" onClick={onCancel}>
          {t("Web.Stop")}
        </Button>
      ) : (
        <Button size="sm" disabled={disabled} onClick={onStart}>
          {t("Coach.ExplainGame")}
        </Button>
      )}
    </Stack>
  );
}

/** Mosse della partita con una spiegazione del Coach: un tocco ci porta la scacchiera. */
function ExplainedMoves() {
  const { t } = useTranslation();
  const store = useContext(TreeStateContext)!;
  const root = useStore(store, (s) => s.root);
  const goToMove = useStore(store, (s) => s.goToMove);
  const moves = useMemo(() => {
    const list: { path: number[]; label: string; color?: string }[] = [];
    let node = root;
    let depth = 0;
    while (node.children.length > 0) {
      node = node.children[0];
      depth++;
      if (!getCoachText(node.comment)) continue;
      const annotation = node.annotations.find((a) => isBasicAnnotation(a));
      list.push({
        path: Array(depth).fill(0),
        label: `${Math.ceil(node.halfMoves / 2)}${node.halfMoves % 2 === 1 ? "." : "..."} ${node.san}${annotation ?? ""}`,
        color: annotation ? ANNOTATION_INFO[annotation].color : undefined,
      });
    }
    return list;
  }, [root]);
  if (moves.length === 0) return null;
  return (
    <Card withBorder padding="xs">
      <Text size="xs" c="dimmed" mb={6}>
        {t("Web.ExplainedMoves")}
      </Text>
      <Group gap={6}>
        {moves.map((m) => (
          <UnstyledButton key={m.path.length} onClick={() => goToMove(m.path)}>
            <Badge variant="light" color={m.color ?? "gray"} style={{ cursor: "pointer" }}>
              {m.label}
            </Badge>
          </UnstyledButton>
        ))}
      </Group>
    </Card>
  );
}
