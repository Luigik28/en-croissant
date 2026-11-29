import type { DrawShape } from "@lichess-org/chessground/draw";
import {
  Alert,
  Badge,
  Button,
  Divider,
  Group,
  Loader,
  Paper,
  Select,
  SimpleGrid,
  Stack,
  Text,
  Title,
} from "@mantine/core";
import {
  IconAlertCircle,
  IconCheck,
  IconEye,
  IconPlayerPlay,
  IconPuzzle,
  IconRepeat,
  IconSwords,
  IconX,
} from "@tabler/icons-react";
import { type NormalMove, makeSquare, makeUci } from "chessops";
import { makeSan, parseSan } from "chessops/san";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { type Card, createEmptyCard, fsrs, generatorParameters, Rating } from "ts-fsrs";
import {
  commands,
  type StudyAspect,
  type StudyExercise,
  type StudyGameKey,
  type StudyMoveCheck,
} from "@/bindings";
import { positionFromFen } from "@/utils/chessops";
import { aspectTitle } from "./aspects";
import ExerciseBoard from "./ExerciseBoard";
import { numberedMoves, useStudyActions } from "./studyActions";
import {
  dateLabel,
  lineLabel,
  moveLabel,
  useStudyExercises,
  useStudyLesson,
  useStudyReport,
} from "./studyData";

// Esercizio (fork), terzo passo del piano di studi:
// - le posizioni appena prima dei propri errori, da risolvere sulla scacchiera; la mossa la giudica
//   Stockfish (vale se è la migliore o "Eccellente") e la ripetizione dilazionata è FSRS, come la
//   modalità pratica dell'app (giusto = "Bene", sbagliato = "Di nuovo");
// - i puzzle dell'app con il tema dei punti deboli;
// - la teoria delle aperture da allenare in modalità pratica e lo sparring contro Stockfish.

const scheduler = fsrs(generatorParameters({ enable_fuzz: true }));

/** Profondità di Stockfish per giudicare la mossa (circa un secondo). */
const CHECK_DEPTH = 16;

type Phase = "solve" | "checking" | "right" | "wrong";

const exKey = (e: StudyExercise) => `${e.db}#${e.gameId}#${e.ply}`;

/** Scheda FSRS dal JSON salvato (le date tornano stringhe). */
function parseCard(json: string | null): Card {
  if (!json) return createEmptyCard();
  try {
    const c = JSON.parse(json);
    return {
      ...c,
      due: new Date(c.due),
      last_review: c.last_review ? new Date(c.last_review) : undefined,
    };
  } catch {
    return createEmptyCard();
  }
}

/** L'esercizio riguarda il punto debole? Stesse regole del rapporto di diagnosi. */
function matches(e: StudyExercise, key: string) {
  const [family, ...rest] = key.split(":");
  const arg = rest.join(":");
  switch (family) {
    case "missed":
      return e.missed.includes(arg);
    case "allowed":
      return e.allowed.includes(arg);
    case "unpunished":
      return e.toPunish;
    case "time":
      return e.timeTrouble === true;
    case "conversion":
      return e.situation === "winning";
    case "defense":
      return e.situation === "losing";
    case "phase":
      return e.phase === arg;
    case "endgame":
      return e.endgame === arg;
    case "opening":
      return (e.opening ?? "").split(":")[0].trim() === arg;
    default:
      return true;
  }
}

/** Tema dei puzzle di Lichess per un punto debole, se ce n'è uno adatto. */
function puzzleTheme(a: StudyAspect): string | null {
  switch (a.family) {
    case "missed":
    case "allowed":
      return a.arg === "materialGain" ? "advantage" : a.arg;
    case "unpunished":
      return "hangingPiece";
    case "endgame":
      return a.arg;
    case "conversion":
      return "crushing";
    case "defense":
      return "defensiveMove";
    case "phase":
      return a.arg;
    case "opening":
      return "opening";
    default:
      return null;
  }
}

const plain = (san: string) => san.replace(/[+#]/g, "");

/** Freccia di una mossa SAN nella posizione. */
function arrow(fen: string, san: string, brush: string): DrawShape | null {
  const [pos] = positionFromFen(fen);
  if (!pos) return null;
  const m = parseSan(pos, san);
  if (!m || !("from" in m)) return null;
  return { orig: makeSquare(m.from), dest: makeSquare(m.to), brush };
}

export default function ExercisePanel({
  games,
  playerOf,
}: {
  games: StudyGameKey[];
  playerOf: Map<string, string>;
}) {
  const { t } = useTranslation();
  const { data: exercises, mutate, isLoading } = useStudyExercises(games);
  const { data: report } = useStudyReport(games);
  const { data: lesson } = useStudyLesson(games);
  const actions = useStudyActions(playerOf);
  const [filter, setFilter] = useState("all");
  const [currentKey, setCurrentKey] = useState<string | null>(null);
  const [phase, setPhase] = useState<Phase>("solve");
  const [check, setCheck] = useState<StudyMoveCheck | null>(null);
  const [checkError, setCheckError] = useState<string | null>(null);
  // Istante di riferimento per le ripetizioni scadute: si aggiorna a ogni esercizio.
  const [now, setNow] = useState(() => Date.now());

  if (games.length === 0) {
    return <Text c="dimmed">{t("Study.NeedDiagnosis")}</Text>;
  }

  const weaknesses = (report?.aspects ?? []).filter((a) => a.weakness).slice(0, 5);
  const all = exercises ?? [];
  const list = filter === "all" || filter === "due" ? all : all.filter((e) => matches(e, filter));
  const isNew = (e: StudyExercise) => e.card == null;
  const isDue = (e: StudyExercise) => e.card != null && (e.due ?? 0) <= now;
  const due = list.filter(isDue).sort((a, b) => (a.due ?? 0) - (b.due ?? 0));
  const fresh = list.filter(isNew);
  const learned = list.filter((e) => e.card != null && !isDue(e));
  // Prima le ripetizioni scadute, poi gli esercizi nuovi (dagli errori più costosi).
  const queue = filter === "due" ? due : [...due, ...fresh];
  const current = all.find((e) => exKey(e) === currentKey) ?? null;

  function next() {
    const e = queue.find((x) => exKey(x) !== currentKey) ?? queue[0];
    setCurrentKey(e ? exKey(e) : null);
    setNow(Date.now());
    setPhase("solve");
    setCheck(null);
    setCheckError(null);
  }

  // Aggiorna la ripetizione (FSRS) e la salva in study.db.
  async function grade(e: StudyExercise, correct: boolean) {
    const card = parseCard(e.card);
    const { card: nextCard } = scheduler.repeat(card, new Date())[
      correct ? Rating.Good : Rating.Again
    ];
    const json = JSON.stringify(nextCard);
    const dueMs = nextCard.due.getTime();
    await commands.studyExerciseReview(e.db, e.gameId, e.ply, json, dueMs, correct);
    mutate(
      (old) =>
        old?.map((x) =>
          exKey(x) === exKey(e)
            ? {
                ...x,
                card: json,
                due: dueMs,
                reps: x.reps + 1,
                lapses: x.lapses + (correct ? 0 : 1),
                lastCorrect: correct,
              }
            : x,
        ),
      { revalidate: false },
    );
  }

  async function onMove(move: NormalMove) {
    if (!current || phase !== "solve") return;
    const [pos] = positionFromFen(current.fen);
    if (!pos) return;
    const san = makeSan(pos, move);
    // La mossa migliore della partita: giusta senza chiedere al motore.
    if (plain(san) === plain(current.bestSan)) {
      setCheck({
        san,
        bestSan: current.bestSan,
        bestLine: current.bestLine,
        loss: 0,
        category: "best",
      });
      setPhase("right");
      await grade(current, true);
      return;
    }
    if (!actions.engine) {
      setCheck({
        san,
        bestSan: current.bestSan,
        bestLine: current.bestLine,
        loss: current.loss,
        category: "unknown",
      });
      setCheckError(t("Study.Exercise.NoEngine"));
      setPhase("wrong");
      await grade(current, false);
      return;
    }
    setPhase("checking");
    const res = await commands.studyCheckMove(
      actions.engine.path,
      current.fen,
      makeUci(move),
      CHECK_DEPTH,
    );
    if (res.status === "error") {
      setCheckError(res.error);
      setPhase("solve");
      return;
    }
    const ok = res.data.category === "best" || res.data.category === "excellent";
    setCheck(res.data);
    setPhase(ok ? "right" : "wrong");
    await grade(current, ok);
  }

  async function giveUp() {
    if (!current) return;
    setCheck({
      san: "",
      bestSan: current.bestSan,
      bestLine: current.bestLine,
      loss: 0,
      category: "unknown",
    });
    setPhase("wrong");
    await grade(current, false);
  }

  const orientation = current?.color === "b" ? "black" : "white";
  const shapes: DrawShape[] =
    current && phase !== "solve" && phase !== "checking"
      ? [
          arrow(current.fen, current.bestSan, "green"),
          check?.san && plain(check.san) !== plain(current.bestSan)
            ? arrow(current.fen, check.san, phase === "right" ? "blue" : "red")
            : null,
        ].filter((s): s is DrawShape => s !== null)
      : [];

  const options = [
    { value: "all", label: t("Study.Exercise.All", { n: all.length }) },
    { value: "due", label: t("Study.Exercise.OnlyDue") },
    ...weaknesses.map((a) => ({
      value: a.key,
      label: `${aspectTitle(a, t)} (${all.filter((e) => matches(e, a.key)).length})`,
    })),
  ];

  // Aperture da allenare: i "buchi" della Lezione con un punto di uscita dell'allievo.
  const holes = (lesson?.openings ?? [])
    .filter((o) => o.weak)
    .map((o) => ({ o, exit: o.exits.find((e) => e.byUser && e.theory.length > 0) }))
    .filter((h) => h.exit)
    .slice(0, 6);

  return (
    <Paper withBorder style={{ borderWidth: 2 }} p="md">
      <Stack>
        <div>
          <Title order={3}>{t("Study.Step.Exercise")}</Title>
          <Text size="sm" c="dimmed">
            {t("Study.Exercise.Desc")}
          </Text>
        </div>

        <Divider label={t("Study.Exercise.Positions")} labelPosition="left" />
        {isLoading && <Loader size="sm" />}
        <Group align="flex-end">
          <Select
            w={360}
            label={t("Study.Exercise.Filter")}
            allowDeselect={false}
            data={options}
            value={filter}
            onChange={(v) => {
              setFilter(v ?? "all");
              setCurrentKey(null);
            }}
          />
          <Group gap="xs" pb={4}>
            <Badge variant="light" color="blue">
              {t("Study.Exercise.New", { n: fresh.length })}
            </Badge>
            <Badge variant="light" color="orange">
              {t("Study.Exercise.Due", { n: due.length })}
            </Badge>
            <Badge variant="light" color="teal">
              {t("Study.Exercise.Learned", { n: learned.length })}
            </Badge>
          </Group>
        </Group>

        {!current ? (
          <Group>
            <Button
              leftSection={<IconPlayerPlay size="1rem" />}
              disabled={queue.length === 0}
              onClick={next}
            >
              {t("Study.Exercise.Start")}
            </Button>
            {queue.length === 0 && exercises && (
              <Text c="dimmed">{t("Study.Exercise.NothingDue")}</Text>
            )}
          </Group>
        ) : (
          <SimpleGrid cols={{ base: 1, md: 2 }} spacing="lg">
            <ExerciseBoard
              fen={current.fen}
              orientation={orientation}
              interactive={phase === "solve"}
              shapes={shapes}
              onMove={onMove}
            />
            <Stack gap="xs">
              <Text fw={700}>
                {t(
                  current.color === "w"
                    ? "Study.Exercise.WhiteToMove"
                    : "Study.Exercise.BlackToMove",
                )}
              </Text>
              <Text size="sm" c="dimmed">
                {dateLabel(current.date)} · {current.opening ?? "?"} ·{" "}
                {t(`Study.Phase.${current.phase}`)}
                {current.reps > 0 ? ` · ${t("Study.Exercise.Seen", { n: current.reps })}` : ""}
              </Text>
              {phase === "solve" && (
                <>
                  <Text size="sm">{t("Study.Exercise.FindBest")}</Text>
                  <Group>
                    <Button
                      size="xs"
                      variant="subtle"
                      leftSection={<IconEye size="0.9rem" />}
                      onClick={giveUp}
                    >
                      {t("Study.Exercise.ShowSolution")}
                    </Button>
                  </Group>
                </>
              )}
              {phase === "checking" && (
                <Group gap="xs">
                  <Loader size="xs" />
                  <Text size="sm" c="dimmed">
                    {t("Study.Exercise.Checking")}
                  </Text>
                </Group>
              )}
              {(phase === "right" || phase === "wrong") && check && (
                <>
                  <Alert
                    color={phase === "right" ? "teal" : "red"}
                    icon={phase === "right" ? <IconCheck size="1rem" /> : <IconX size="1rem" />}
                  >
                    {phase === "right"
                      ? plain(check.san) === plain(current.bestSan)
                        ? t("Study.Exercise.Right")
                        : t("Study.Exercise.AlsoGood", { move: check.san })
                      : check.san
                        ? t("Study.Exercise.Wrong", {
                            move: check.san,
                            loss: Math.round(check.loss),
                          })
                        : t("Study.Exercise.Solution")}
                  </Alert>
                  <Text size="sm">
                    {t("Study.Exercise.BestLine")}:{" "}
                    {lineLabel(
                      current.ply,
                      check.bestLine.length ? check.bestLine : [current.bestSan],
                    )}
                  </Text>
                  <Text size="sm">
                    {t("Study.Exercise.InGame", {
                      move: moveLabel(current.ply, current.san),
                      loss: Math.round(current.loss),
                    })}
                  </Text>
                  {(current.missed.length > 0 || current.allowed.length > 0) && (
                    <Text size="sm" c="dimmed">
                      {[
                        ...current.missed.map((m) =>
                          t("Study.Exercise.MissedTheme", {
                            theme: t(`Study.Theme.${m}`, { defaultValue: m }),
                          }),
                        ),
                        ...current.allowed.map((m) =>
                          t("Study.Exercise.AllowedTheme", {
                            theme: t(`Study.Theme.${m}`, { defaultValue: m }),
                          }),
                        ),
                      ].join(" · ")}
                    </Text>
                  )}
                  {checkError && (
                    <Text size="xs" c="dimmed">
                      {checkError}
                    </Text>
                  )}
                  <Group>
                    <Button leftSection={<IconPlayerPlay size="1rem" />} onClick={next}>
                      {t("Study.Exercise.Next")}
                    </Button>
                    <Button
                      variant="subtle"
                      onClick={() =>
                        actions.openGame({
                          db: current.db,
                          gameId: current.gameId,
                          ply: current.ply - 1,
                          date: current.date,
                        })
                      }
                    >
                      {t("Study.Exercise.OpenGame")}
                    </Button>
                  </Group>
                </>
              )}
              {phase === "solve" && checkError && (
                <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
                  {checkError}
                </Alert>
              )}
            </Stack>
          </SimpleGrid>
        )}

        <Divider label={t("Study.Exercise.Puzzles")} labelPosition="left" />
        <Text size="sm" c="dimmed">
          {t("Study.Exercise.PuzzlesDesc")}
        </Text>
        <Group gap="xs">
          {weaknesses
            .map((a) => ({ a, theme: puzzleTheme(a) }))
            .filter((x): x is { a: StudyAspect; theme: string } => x.theme !== null)
            .map(({ a, theme }) => (
              <Button
                key={a.key}
                size="xs"
                variant="light"
                leftSection={<IconPuzzle size="0.9rem" />}
                onClick={() => actions.openPuzzles(theme)}
              >
                {aspectTitle(a, t)}
              </Button>
            ))}
          {weaknesses.length === 0 && <Text c="dimmed">{t("Study.Report.NoWeaknesses")}</Text>}
        </Group>

        <Divider label={t("Study.Exercise.Theory")} labelPosition="left" />
        <Text size="sm" c="dimmed">
          {t("Study.Exercise.TheoryDesc")}
        </Text>
        {holes.length === 0 && <Text c="dimmed">{t("Study.Exercise.NoHoles")}</Text>}
        <Stack gap={6}>
          {holes.map(({ o, exit }) => {
            const color = o.color === "w" ? "w" : "b";
            const name = `${o.family} (${t(color === "w" ? "Study.Lesson.White" : "Study.Lesson.Black")})`;
            return (
              <Paper key={o.key} withBorder p="xs">
                <Group justify="space-between">
                  <div>
                    <Text size="sm" fw={600}>
                      {name}
                    </Text>
                    <Text size="xs" c="dimmed">
                      {t("Study.Lesson.ExitAfter", {
                        line: numberedMoves(exit!.line) || t("Study.Lesson.Start"),
                        games: exit!.games,
                      })}
                    </Text>
                  </div>
                  <Group gap="xs">
                    <Button
                      size="xs"
                      variant="light"
                      leftSection={<IconRepeat size="0.9rem" />}
                      onClick={() => actions.openRepertoire(name, exit!.line, color)}
                    >
                      {t("Study.Lesson.Practice")}
                    </Button>
                    <Button
                      size="xs"
                      variant="light"
                      leftSection={<IconSwords size="0.9rem" />}
                      onClick={async () => {
                        const theoryLine = await commands.studyTheory(exit!.line, color, 10);
                        await actions.openSparring(
                          name,
                          theoryLine?.mainLine ?? exit!.line,
                          color,
                          lesson?.playerElo ?? null,
                        );
                      }}
                    >
                      {t("Study.Lesson.Sparring")}
                    </Button>
                  </Group>
                </Group>
              </Paper>
            );
          })}
        </Stack>
      </Stack>
    </Paper>
  );
}
