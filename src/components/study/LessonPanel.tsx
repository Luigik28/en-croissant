import {
  Accordion,
  ActionIcon,
  Alert,
  Badge,
  Button,
  Divider,
  Group,
  Loader,
  Paper,
  SegmentedControl,
  Stack,
  Text,
  Title,
  Tooltip,
} from "@mantine/core";
import {
  IconAlertCircle,
  IconFolder,
  IconPlayerPlay,
  IconRepeat,
  IconSwords,
} from "@tabler/icons-react";
import { openPath } from "@tauri-apps/plugin-opener";
import { useAtomValue } from "jotai";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type LessonGroup,
  type OpeningExit,
  type OpeningLesson,
  type StudyExample,
  type StudyGameKey,
} from "@/bindings";
import { aiSettings, coachConfigAtom, defaultAi } from "@/components/panels/coach/coach";
import { aspectStats, aspectTitle } from "./aspects";
import LessonCard from "./LessonCard";
import { numberedMoves, useStudyActions } from "./studyActions";
import { moveLabel, pct, useAiCalls, useStudyLesson, useStudyReport } from "./studyData";

// Lezione (fork), secondo passo del piano di studi. Tre sezioni:
// - Punti deboli: i punti deboli della Diagnosi con la base di conoscenza e la lezione dell'AI;
// - Aperture: per colore, risultati, punti di uscita dalla teoria (mosse giocate contro le mosse
//   dell'elenco aperture dell'app, con il giudizio di Stockfish), repertorio da allenare e sparring;
// - Strutture e finali: le partite raggruppate per struttura di pedoni, squilibrio e finale.
// I numeri sono del backend (Rust); l'AI spiega solo quei fatti.

type Section = "weak" | "openings" | "structures";

const FAMILIES = ["structure", "imbalance", "endgame"] as const;

export default function LessonPanel({
  games,
  playerOf,
}: {
  /** Partite selezionate e già classificate. */
  games: StudyGameKey[];
  playerOf: Map<string, string>;
}) {
  const { t } = useTranslation();
  const [section, setSection] = useState<Section>("weak");
  const { data: report, mutate: mutateReport } = useStudyReport(games);
  const { data: lesson, mutate: mutateLesson, error, notesDir } = useStudyLesson(games);
  const config = useAtomValue(coachConfigAtom);
  const ai = defaultAi(config);
  const { busy, errors, run } = useAiCalls();
  const actions = useStudyActions(playerOf);
  const canExplain = !!ai && busy === null;

  const openExample = (e: StudyExample) =>
    actions.openGame({ db: e.db, gameId: e.gameId, ply: e.ply, date: e.date });

  if (games.length === 0) {
    return <Text c="dimmed">{t("Study.NeedDiagnosis")}</Text>;
  }

  const overall = Math.round(lesson?.score ?? 0);
  const weaknesses = (report?.aspects ?? []).filter((a) => a.weakness).slice(0, 5);

  // Punti deboli della Diagnosi.
  const weakSection = !report ? (
    <Loader size="sm" />
  ) : weaknesses.length === 0 ? (
    <Text c="dimmed">{t("Study.Report.NoWeaknesses")}</Text>
  ) : (
    <Accordion variant="separated" defaultValue={weaknesses[0]?.key}>
      {weaknesses.map((a) => (
        <Accordion.Item key={a.key} value={a.key}>
          <Accordion.Control>
            <Group justify="space-between" wrap="nowrap" pr="sm">
              <Text fw={600}>{aspectTitle(a, t)}</Text>
              <Group gap={6}>
                {a.lesson && (
                  <Badge variant="light" color="teal">
                    {t("Study.Lesson.Done")}
                  </Badge>
                )}
                <Badge color="red" variant="light">
                  {t("Study.Report.CostBadge", {
                    cost: (a.cost / Math.max(1, report.overview.games)).toFixed(1),
                  })}
                </Badge>
              </Group>
            </Group>
          </Accordion.Control>
          <Accordion.Panel>
            <LessonCard
              stats={[aspectStats(a, t)]}
              knowledge={a.knowledge}
              examples={a.examples}
              onOpenExample={openExample}
              explanation={a.lesson}
              busy={busy === a.key}
              error={errors[a.key]}
              canExplain={canExplain}
              onExplain={() =>
                ai &&
                run(
                  a.key,
                  () => commands.studyLessonAspect(a, report.overview.games, aiSettings(ai)),
                  () => mutateReport(),
                )
              }
            />
          </Accordion.Panel>
        </Accordion.Item>
      ))}
    </Accordion>
  );

  // Un punto di uscita dalla teoria: mosse giocate, mosse di teoria e azioni.
  function exitBox(o: OpeningLesson, e: OpeningExit) {
    const ply = e.line.length + 1;
    const color = o.color === "w" ? "w" : "b";
    const name = `${o.family} (${t(color === "w" ? "Study.Lesson.White" : "Study.Lesson.Black")})`;
    const played = e.played
      .map((p) => {
        const verdict =
          p.loss == null
            ? ""
            : p.loss <= 2
              ? `, ${t("Study.Lesson.GoodMove")}`
              : `, ${t("Study.Lesson.LosesPoints", { n: Math.round(p.loss) })}`;
        return `${moveLabel(ply, p.san)} (${t("Study.Lesson.GamesScore", {
          games: p.games,
          score: Math.round(p.score),
        })}${verdict})`;
      })
      .join(" · ");
    const theory = e.theory.map((m) => `${moveLabel(ply, m.san)} — ${m.name}`).join(" · ");
    return (
      <Paper key={e.fen} withBorder p="xs">
        <Stack gap={4}>
          <Text size="sm" fw={600}>
            {t("Study.Lesson.ExitAfter", {
              line: numberedMoves(e.line) || t("Study.Lesson.Start"),
              games: e.games,
            })}{" "}
            <Text span size="sm" c={e.byUser ? "orange" : "dimmed"}>
              {e.byUser ? t("Study.Lesson.ExitYou") : t("Study.Lesson.ExitOpponent")}
            </Text>
          </Text>
          {played && (
            <Text size="sm">
              {t("Study.Lesson.Played")}: {played}
            </Text>
          )}
          <Text size="sm">
            {t("Study.Lesson.Theory")}: {theory || t("Study.Lesson.NoTheory")}
          </Text>
          <Group gap="xs">
            <Button
              size="xs"
              variant="subtle"
              leftSection={<IconPlayerPlay size="0.9rem" />}
              onClick={() =>
                actions.openGame({
                  db: e.exampleDb,
                  gameId: e.exampleGame,
                  ply: e.line.length,
                  date: e.exampleDate,
                })
              }
            >
              {t("Study.Lesson.OpenLast")}
            </Button>
            {e.theory.length > 0 && (
              <Button
                size="xs"
                variant="light"
                leftSection={<IconRepeat size="0.9rem" />}
                onClick={() => actions.openRepertoire(name, e.line, color)}
              >
                {t("Study.Lesson.Practice")}
              </Button>
            )}
            <Button
              size="xs"
              variant="light"
              leftSection={<IconSwords size="0.9rem" />}
              onClick={async () => {
                const theoryLine = await commands.studyTheory(e.line, color, 10);
                await actions.openSparring(
                  name,
                  theoryLine?.mainLine ?? e.line,
                  color,
                  lesson?.playerElo ?? null,
                );
              }}
            >
              {t("Study.Lesson.Sparring")}
            </Button>
          </Group>
        </Stack>
      </Paper>
    );
  }

  function openingItem(o: OpeningLesson) {
    return (
      <Accordion.Item key={o.key} value={o.key}>
        <Accordion.Control>
          <Group justify="space-between" wrap="nowrap" pr="sm">
            <Text fw={600}>
              {o.family}
              {o.eco ? ` (${o.eco})` : ""}
            </Text>
            <Group gap={6}>
              {o.weak && (
                <Tooltip
                  label={o.reasons.map((r) => t(`Study.Lesson.Reason.${r}`)).join(" · ")}
                  withArrow
                >
                  <Badge color="red" variant="light">
                    {t("Study.Lesson.Hole")}
                  </Badge>
                </Tooltip>
              )}
              <Badge variant="default">
                {t("Study.Lesson.GamesScore", { games: o.games, score: Math.round(o.score) })}
              </Badge>
            </Group>
          </Group>
        </Accordion.Control>
        <Accordion.Panel>
          <LessonCard
            stats={[
              t("Study.Lesson.OpeningResults", {
                wins: o.wins,
                draws: o.draws,
                losses: o.losses,
                score: Math.round(o.score),
                overall,
              }),
              t("Study.Lesson.OpeningExit", {
                move: Math.round(o.avgExitMove),
                avg: Math.round(lesson?.avgExitMove ?? 0),
                n: o.userExits,
                games: o.games,
              }),
              t("Study.Lesson.OpeningCost", {
                errors: o.errors,
                cost: (o.cost / Math.max(1, o.games)).toFixed(1),
              }),
              ...(o.structureTitle
                ? [t("Study.Lesson.TypicalStructure", { name: o.structureTitle })]
                : []),
            ]}
            note={o.note}
            noteHint={`${o.family}.md`}
            examples={[]}
            onOpenExample={openExample}
            explanation={o.explanation}
            busy={busy === o.key}
            error={errors[o.key]}
            canExplain={canExplain && !!lesson}
            onExplain={() =>
              ai &&
              lesson &&
              run(
                o.key,
                () =>
                  commands.studyLessonOpening(
                    o,
                    lesson.games,
                    lesson.score,
                    lesson.avgExitMove,
                    aiSettings(ai),
                  ),
                () => mutateLesson(),
              )
            }
          >
            <Stack gap={6}>{o.exits.map((e) => exitBox(o, e))}</Stack>
            <Text size="xs" c="dimmed">
              {t("Study.Lesson.TheoryNote")}
            </Text>
          </LessonCard>
        </Accordion.Panel>
      </Accordion.Item>
    );
  }

  const openingsSection = !lesson ? (
    <Loader size="sm" />
  ) : lesson.openings.length === 0 ? (
    <Text c="dimmed">{t("Study.Lesson.NoOpenings")}</Text>
  ) : (
    <Stack>
      {(["w", "b"] as const).map((c) => {
        const list = lesson.openings.filter((o) => o.color === c);
        if (list.length === 0) return null;
        return (
          <Stack key={c} gap="xs">
            <Divider
              label={t(c === "w" ? "Study.Lesson.WithWhite" : "Study.Lesson.WithBlack")}
              labelPosition="left"
            />
            <Accordion variant="separated">{list.map(openingItem)}</Accordion>
          </Stack>
        );
      })}
    </Stack>
  );

  function groupItem(g: LessonGroup) {
    return (
      <Accordion.Item key={g.key} value={g.key}>
        <Accordion.Control>
          <Group justify="space-between" wrap="nowrap" pr="sm">
            <Text fw={600}>{g.title}</Text>
            <Group gap={6}>
              {g.weak && (
                <Badge color="red" variant="light">
                  {t("Study.Lesson.ToStudy")}
                </Badge>
              )}
              <Badge variant="default">
                {t("Study.Lesson.GamesScore", { games: g.games, score: Math.round(g.score) })}
              </Badge>
            </Group>
          </Group>
        </Accordion.Control>
        <Accordion.Panel>
          <LessonCard
            stats={[
              t("Study.Lesson.OpeningResults", {
                wins: g.wins,
                draws: g.draws,
                losses: g.losses,
                score: Math.round(g.score),
                overall,
              }),
              g.baseline != null
                ? t("Study.Lesson.GroupErrors", {
                    errors: g.errors,
                    moves: g.moves,
                    pct: pct(g.errors, g.moves),
                    baseline: Math.round(g.baseline * 100),
                  })
                : t("Study.Lesson.GroupErrorsPlain", {
                    errors: g.errors,
                    moves: g.moves,
                    pct: pct(g.errors, g.moves),
                  }),
              t("Study.Lesson.GroupCost", { cost: (g.cost / Math.max(1, g.games)).toFixed(1) }),
            ]}
            knowledge={g.knowledge}
            note={g.note}
            noteHint={`${g.arg.split(":")[0]}.md`}
            examples={g.examples}
            onOpenExample={openExample}
            explanation={g.explanation}
            busy={busy === g.key}
            error={errors[g.key]}
            canExplain={canExplain && !!lesson}
            onExplain={() =>
              ai &&
              lesson &&
              run(
                g.key,
                () => commands.studyLessonGroup(g, lesson.games, lesson.score, aiSettings(ai)),
                () => mutateLesson(),
              )
            }
          />
        </Accordion.Panel>
      </Accordion.Item>
    );
  }

  const structuresSection = !lesson ? (
    <Loader size="sm" />
  ) : lesson.groups.length === 0 ? (
    <Text c="dimmed">{t("Study.Lesson.NoGroups")}</Text>
  ) : (
    <Stack>
      {FAMILIES.map((f) => {
        const list = lesson.groups.filter((g) => g.family === f);
        if (list.length === 0) return null;
        return (
          <Stack key={f} gap="xs">
            <Divider label={t(`Study.Lesson.Family.${f}`)} labelPosition="left" />
            <Accordion variant="separated">{list.map(groupItem)}</Accordion>
          </Stack>
        );
      })}
    </Stack>
  );

  return (
    <Paper withBorder style={{ borderWidth: 2 }} p="md">
      <Stack>
        <div>
          <Title order={3}>{t("Study.Step.Lesson")}</Title>
          <Text size="sm" c="dimmed">
            {t("Study.Lesson.Desc")}
          </Text>
        </div>
        {!ai && (
          <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
            {t("Coach.NoAi")}
          </Alert>
        )}
        {error && (
          <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
            {String(error)}
          </Alert>
        )}
        <Group justify="space-between">
          <SegmentedControl
            value={section}
            onChange={(v) => setSection(v as Section)}
            data={[
              { value: "weak", label: t("Study.Lesson.Weak") },
              { value: "openings", label: t("Study.Lesson.Openings") },
              { value: "structures", label: t("Study.Lesson.Structures") },
            ]}
          />
          {notesDir && (
            <Group gap={4}>
              <Text size="xs" c="dimmed">
                {t("Study.Lesson.NotesFolder")}
              </Text>
              <Tooltip label={notesDir} withArrow>
                <ActionIcon variant="subtle" onClick={() => openPath(notesDir)}>
                  <IconFolder size="1.1rem" />
                </ActionIcon>
              </Tooltip>
            </Group>
          )}
        </Group>
        {section === "weak" && weakSection}
        {section === "openings" && openingsSection}
        {section === "structures" && structuresSection}
      </Stack>
    </Paper>
  );
}
