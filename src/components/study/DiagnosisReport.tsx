import {
  Alert,
  Badge,
  Button,
  Collapse,
  Divider,
  Group,
  Loader,
  Paper,
  Stack,
  Table,
  Text,
  Title,
  UnstyledButton,
} from "@mantine/core";
import {
  IconAlertCircle,
  IconChevronDown,
  IconChevronRight,
  IconReload,
  IconSparkles,
} from "@tabler/icons-react";
import { useAtomValue } from "jotai";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  type CoachError,
  commands,
  type StudyAspect,
  type StudyExample,
  type StudyGameKey,
} from "@/bindings";
import {
  aiSettings,
  coachConfigAtom,
  coachErrorMessage,
  defaultAi,
} from "@/components/panels/coach/coach";
import { aspectStats, aspectTitle } from "./aspects";
import { useStudyActions } from "./studyActions";
import { dateLabel, moveLabel, pct, useStudyReport } from "./studyData";

// Diagnosi, punti 4 e 5 (fork): rapporto con i punti deboli ordinati per costo (calcolati in Rust
// dal dataset di study.db) e spiegazione dell'AI di ciascuno. Gli esempi aprono la partita sulla
// scacchiera, alla mossa sbagliata; le spiegazioni restano salvate finché i dati non cambiano.

/** Punti deboli mostrati: i più costosi. */
const MAX_WEAKNESSES = 5;

export default function DiagnosisReport({
  games,
  playerOf,
}: {
  /** Partite selezionate e già classificate. */
  games: StudyGameKey[];
  /** Nome del giocatore in ogni database, per ritrovare le partite. */
  playerOf: Map<string, string>;
}) {
  const { t } = useTranslation();
  const { data: report, isLoading, mutate } = useStudyReport(games);
  const config = useAtomValue(coachConfigAtom);
  const ai = defaultAi(config);
  const [busy, setBusy] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [showAll, setShowAll] = useState(false);
  const { openGame } = useStudyActions(playerOf);

  if (games.length === 0) return null;
  if (isLoading || !report) {
    return (
      <Group gap="xs">
        <Loader size="xs" />
        <Text size="sm" c="dimmed">
          {t("Study.Report.Loading")}
        </Text>
      </Group>
    );
  }

  const o = report.overview;
  const weaknesses = report.aspects.filter((a) => a.weakness).slice(0, MAX_WEAKNESSES);
  const perGame = (cost: number) => (cost / Math.max(1, o.games)).toFixed(1);

  // Spiega un punto debole con l'AI predefinita; il testo resta salvato in study.db.
  async function explain(a: StudyAspect): Promise<boolean> {
    if (!ai) return false;
    setBusy(a.key);
    setErrors((e) => ({ ...e, [a.key]: "" }));
    const res = await commands.studyExplain(a, o.games, aiSettings(ai));
    setBusy(null);
    if (res.status === "error") {
      setErrors((e) => ({ ...e, [a.key]: coachErrorMessage(res.error as CoachError, t) }));
      return false;
    }
    await mutate();
    return true;
  }

  async function explainAll() {
    for (const a of weaknesses) {
      if (a.explanation) continue;
      if (!(await explain(a))) break;
    }
  }

  // Apre la partita dell'esempio in una nuova scheda, sulla mossa sbagliata.
  function openExample(e: StudyExample) {
    return openGame({ db: e.db, gameId: e.gameId, ply: e.ply, date: e.date });
  }

  return (
    <Stack gap="sm">
      <Divider label={t("Study.Report.Title")} labelPosition="left" />
      <Text>
        {t("Study.Report.Overview", {
          games: o.games,
          wins: o.wins,
          draws: o.draws,
          losses: o.losses,
          thrown: o.thrown,
          errors: o.errors,
          moves: o.moves,
          pct: pct(o.errors, o.moves),
        })}
      </Text>

      {weaknesses.length === 0 ? (
        <Text c="dimmed">{t("Study.Report.NoWeaknesses")}</Text>
      ) : (
        <>
          <Group justify="space-between">
            <Title order={4}>{t("Study.Report.Weaknesses")}</Title>
            <Button
              size="xs"
              variant="light"
              leftSection={<IconSparkles size="1rem" />}
              disabled={!ai || busy !== null || weaknesses.every((a) => a.explanation)}
              onClick={explainAll}
            >
              {t("Study.Report.ExplainAll")}
            </Button>
          </Group>
          {!ai && (
            <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
              {t("Coach.NoAi")}
            </Alert>
          )}
          {weaknesses.map((a, i) => (
            <Paper key={a.key} withBorder p="md">
              <Stack gap={6}>
                <Group justify="space-between" wrap="nowrap" align="flex-start">
                  <Text fw={700}>
                    {i + 1}. {aspectTitle(a, t)}
                  </Text>
                  <Badge color="red" variant="light">
                    {t("Study.Report.CostBadge", { cost: perGame(a.cost) })}
                  </Badge>
                </Group>
                <Text size="sm">{aspectStats(a, t)}</Text>
                {a.thrownGames != null && (
                  <Text size="sm">
                    {t("Study.Stats.thrown", {
                      n: a.thrownGames,
                      games: o.games,
                      pct: pct(a.thrownGames, o.games),
                    })}
                  </Text>
                )}

                {/* Esempi: clic = apri la partita sulla mossa */}
                <Stack gap={2}>
                  {a.examples.map((e) => (
                    <UnstyledButton
                      key={`${e.db}#${e.gameId}#${e.ply}`}
                      onClick={() => openExample(e)}
                    >
                      <Text size="sm" c="blue">
                        {dateLabel(e.date)} · {e.opening ?? "?"} · {moveLabel(e.ply, e.san)}
                        {e.bestSan ? ` (${t("Study.Report.Best")} ${e.bestSan})` : ""} · −
                        {Math.round(e.loss)}
                      </Text>
                    </UnstyledButton>
                  ))}
                </Stack>

                {/* Spiegazione dell'AI */}
                {a.explanation && (
                  <Paper bg="var(--mantine-color-default-hover)" p="sm">
                    <Text size="sm">{a.explanation}</Text>
                  </Paper>
                )}
                {busy === a.key && (
                  <Group gap="xs">
                    <Loader size="xs" />
                    <Text size="sm" c="dimmed">
                      {t("Study.Report.Explaining")}
                    </Text>
                  </Group>
                )}
                {errors[a.key] && (
                  <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
                    {errors[a.key]}
                  </Alert>
                )}
                <Group>
                  <Button
                    size="xs"
                    variant={a.explanation ? "subtle" : "default"}
                    leftSection={
                      a.explanation ? <IconReload size="0.9rem" /> : <IconSparkles size="0.9rem" />
                    }
                    disabled={!ai || busy !== null}
                    onClick={() => explain(a)}
                  >
                    {a.explanation ? t("Study.Report.Regenerate") : t("Study.Report.Explain")}
                  </Button>
                </Group>
              </Stack>
            </Paper>
          ))}
        </>
      )}

      {/* Tutti gli aspetti, per confronto */}
      <UnstyledButton onClick={() => setShowAll((v) => !v)} w="fit-content">
        <Group gap={4}>
          {showAll ? <IconChevronDown size="1rem" /> : <IconChevronRight size="1rem" />}
          <Text size="sm" c="dimmed">
            {t("Study.Report.AllAspects", { n: report.aspects.length })}
          </Text>
        </Group>
      </UnstyledButton>
      <Collapse expanded={showAll}>
        <Table striped withTableBorder>
          <Table.Thead>
            <Table.Tr>
              <Table.Th>{t("Study.Report.Aspect")}</Table.Th>
              <Table.Th>{t("Study.Report.Numbers")}</Table.Th>
              <Table.Th ta="right">{t("Study.Report.CostColumn")}</Table.Th>
            </Table.Tr>
          </Table.Thead>
          <Table.Tbody>
            {report.aspects.map((a) => (
              <Table.Tr key={a.key}>
                <Table.Td>
                  {aspectTitle(a, t)}
                  {a.weakness && (
                    <Badge ml="xs" size="xs" color="red" variant="light">
                      {t("Study.Report.WeakBadge")}
                    </Badge>
                  )}
                </Table.Td>
                <Table.Td>
                  <Text size="sm">{aspectStats(a, t)}</Text>
                </Table.Td>
                <Table.Td ta="right">{perGame(a.cost)}</Table.Td>
              </Table.Tr>
            ))}
          </Table.Tbody>
        </Table>
        <Text size="xs" c="dimmed" mt={4}>
          {t("Study.Report.CostNote")}
        </Text>
      </Collapse>
    </Stack>
  );
}
