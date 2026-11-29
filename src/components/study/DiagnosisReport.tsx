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
import { useNavigate } from "@tanstack/react-router";
import type { TFunction } from "i18next";
import { useAtomValue, useSetAtom } from "jotai";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import useSWR from "swr";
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
import { activeTabAtom, tabsAtom } from "@/state/atoms";
import { createTab } from "@/utils/tabs";

// Diagnosi, punti 4 e 5 (fork): rapporto con i punti deboli ordinati per costo (calcolati in Rust
// dal dataset di study.db) e spiegazione dell'AI di ciascuno. Gli esempi aprono la partita sulla
// scacchiera, alla mossa sbagliata; le spiegazioni restano salvate finché i dati non cambiano.

/** Punti deboli mostrati: i più costosi. */
const MAX_WEAKNESSES = 5;

function pct(n: number, d: number) {
  return d > 0 ? Math.round((100 * n) / d) : 0;
}

/** Titolo di un aspetto. */
export function aspectTitle(a: StudyAspect, t: TFunction): string {
  const arg = a.arg ?? "";
  switch (a.family) {
    case "missed":
    case "allowed":
      return t(`Study.Aspect.${a.family}`, {
        theme: t(`Study.Theme.${arg}`, { defaultValue: arg }),
      });
    case "phase":
      return t("Study.Aspect.phase", { phase: t(`Study.Phase.${arg}`) });
    case "endgame":
      return t(`Study.Endgame.${arg}`, { defaultValue: arg });
    case "opening":
      return t("Study.Aspect.opening", { name: arg });
    default:
      return t(`Study.Aspect.${a.family}`);
  }
}

/** Numeri principali di un aspetto, in una riga. */
function aspectStats(a: StudyAspect, t: TFunction): string {
  switch (a.family) {
    case "missed":
      return t("Study.Stats.missed", {
        occ: a.occasions,
        err: a.errors,
        pct: pct(a.errors, a.occasions),
      });
    case "allowed":
      return t("Study.Stats.allowed", {
        err: a.errors,
        every: Math.round(a.occasions / Math.max(1, a.errors)),
      });
    case "unpunished":
      return t("Study.Stats.unpunished", {
        occ: a.occasions,
        err: a.errors,
        pct: pct(a.errors, a.occasions),
      });
    default: {
      let s = t("Study.Stats.situational", {
        occ: a.occasions,
        err: a.errors,
        pct: pct(a.errors, a.occasions),
      });
      if (a.baseline != null) {
        s += t("Study.Stats.baseline", { pct: Math.round(a.baseline * 100) });
      }
      return s;
    }
  }
}

function moveLabel(ply: number, san: string) {
  const n = Math.ceil(ply / 2);
  return ply % 2 === 1 ? `${n}. ${san}` : `${n}... ${san}`;
}

function dateLabel(date: string | null) {
  if (!date) return "";
  const [y, m, d] = date.split(".");
  return `${d}/${m}/${y}`;
}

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
  const signature = games.map((g) => `${g.db}#${g.id}`).join("|");
  const {
    data: report,
    isLoading,
    mutate,
  } = useSWR(games.length > 0 ? ["study-report", signature] : null, async () => {
    const res = await commands.studyReport(games);
    if (res.status === "error") throw new Error(res.error);
    return res.data;
  });
  const config = useAtomValue(coachConfigAtom);
  const ai = defaultAi(config);
  const [busy, setBusy] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [showAll, setShowAll] = useState(false);
  const setTabs = useSetAtom(tabsAtom);
  const setActiveTab = useSetAtom(activeTabAtom);
  const navigate = useNavigate();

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
  async function openExample(e: StudyExample) {
    const player = playerOf.get(e.db) ?? "";
    const res = await commands.getGames(e.db, {
      player1: player,
      sides: "Any",
      start_date: e.date,
      end_date: e.date,
      options: { skipCount: true, page: 1, pageSize: 10000, sort: "id", direction: "asc" },
    });
    if (res.status === "error") return;
    const game = res.data.data.find((g) => g.id === e.gameId);
    if (!game) return;
    await createTab({
      tab: { name: `${game.white} - ${game.black}`, type: "analysis" },
      setTabs,
      setActiveTab,
      pgn: game.moves,
      headers: game,
      gameOrigin: { kind: "database", database: e.db, gameId: game.id },
      position: Array(e.ply).fill(0),
    });
    navigate({ to: "/" });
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
