import {
  Alert,
  Badge,
  Box,
  Button,
  Divider,
  Group,
  Loader,
  Paper,
  SegmentedControl,
  Stack,
  Table,
  Text,
  Title,
} from "@mantine/core";
import { DateInput } from "@mantine/dates";
import { IconAlertCircle, IconReload, IconSparkles } from "@tabler/icons-react";
import dayjs from "dayjs";
import { useAtom, useAtomValue } from "jotai";
import { useTranslation } from "react-i18next";
import {
  CartesianGrid,
  Legend,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { type AspectTrend, commands, type StudyOverview } from "@/bindings";
import { aiSettings, coachConfigAtom, defaultAi } from "@/components/panels/coach/coach";
import { aspectTitle } from "./aspects";
import DiagnosisRun from "./DiagnosisRun";
import { studySettingsAtom } from "./selection";
import { dateLabel, useAiCalls, useStudyVerify } from "./studyData";
import type { StudySelection } from "./useStudySelection";

// Verifica (fork), quarto passo del piano di studi: le partite analizzate si dividono in "prima"
// e "dopo" l'inizio dell'allenamento (o a metà) e si confrontano risultati, errori e punti deboli,
// con il giudizio di un test statistico calcolato in Rust. Le partite nuove arrivate con un import
// si analizzano da qui; c'è l'andamento a blocchi di partite e il riepilogo degli esercizi.

const COLORS = [
  "var(--mantine-color-red-6)",
  "var(--mantine-color-orange-6)",
  "var(--mantine-color-grape-6)",
  "var(--mantine-color-cyan-6)",
];

const VERDICT_COLOR: Record<string, string> = {
  better: "teal",
  worse: "red",
  same: "gray",
  few: "yellow",
};

function score(o: StudyOverview) {
  const n = o.wins + o.draws + o.losses;
  return n > 0 ? (100 * (o.wins + 0.5 * o.draws)) / n : 0;
}

function per(n: number, d: number, scale = 100) {
  return d > 0 ? (scale * n) / d : 0;
}

/** Tasso di un punto debole: per le tattiche concesse errori ogni 100 mosse, per gli altri %. */
function trendRate(a: AspectTrend, which: "before" | "after") {
  const x = a[which];
  return per(x.errors, x.occasions);
}

export default function VerifyPanel({ selection }: { selection: StudySelection }) {
  const { t, i18n } = useTranslation();
  const [settings, setSettings] = useAtom(studySettingsAtom);
  const from = settings.verifyFrom ?? null;
  const setFrom = (v: string | null) => setSettings((s) => ({ ...s, verifyFrom: v }));
  const { verifyGames, newGames, latestAnalyzed, onFinished } = selection;
  const { data: v, isLoading, mutate } = useStudyVerify(verifyGames, from);
  const config = useAtomValue(coachConfigAtom);
  const ai = defaultAi(config);
  const { busy, errors, run } = useAiCalls();
  const fmt1 = (x: number) => x.toLocaleString(i18n.language, { maximumFractionDigits: 1 });

  const toDate = (d: string | null) => (d ? dayjs(d, "YYYY.MM.DD").toDate() : null);
  const fromDate = (value: unknown) =>
    value ? dayjs(value as string | Date).format("YYYY.MM.DD") : null;

  // Righe del confronto: valore prima, dopo e se più alto è meglio.
  const rows = v
    ? [
        {
          label: t("Study.Verify.Score"),
          before: score(v.before.overview),
          after: score(v.after.overview),
          higherIsBetter: true,
          unit: "%",
        },
        {
          label: t("Study.Verify.ErrorsPer100"),
          before: per(v.before.overview.errors, v.before.overview.moves),
          after: per(v.after.overview.errors, v.after.overview.moves),
          higherIsBetter: false,
          unit: "",
        },
        {
          label: t("Study.Verify.CostPerGame"),
          before: per(v.before.overview.cost, v.before.overview.games, 1),
          after: per(v.after.overview.cost, v.after.overview.games, 1),
          higherIsBetter: false,
          unit: "",
        },
        {
          label: t("Study.Verify.Thrown"),
          before: per(v.before.overview.thrown, v.before.overview.games),
          after: per(v.after.overview.thrown, v.after.overview.games),
          higherIsBetter: false,
          unit: "%",
        },
      ]
    : [];

  const tracked = (v?.aspects ?? []).slice(0, COLORS.length);
  const chartData = (v?.blocks ?? []).map((b) => {
    const point: Record<string, number | string> = {
      name: dateLabel(b.to),
      score: Math.round(score(b.overview)),
      errors: Number(per(b.overview.errors, b.overview.moves).toFixed(1)),
    };
    for (const a of b.aspects) {
      if (tracked.some((x) => x.key === a.key)) {
        point[a.key] = Number(per(a.errors, a.occasions).toFixed(1));
      }
    }
    return point;
  });

  const period = (p: { from: string | null; to: string | null; overview: StudyOverview }) =>
    t("Study.Verify.Period", {
      games: p.overview.games,
      from: dateLabel(p.from),
      to: dateLabel(p.to),
    });

  return (
    <Paper withBorder style={{ borderWidth: 2 }} p="md">
      <Stack>
        <div>
          <Title order={3}>{t("Study.Step.Check")}</Title>
          <Text size="sm" c="dimmed">
            {t("Study.Verify.Desc")}
          </Text>
        </div>

        {/* Partite nuove arrivate con un import, da analizzare. */}
        <Divider label={t("Study.Verify.NewGamesTitle")} labelPosition="left" />
        {newGames.length > 0 ? (
          <>
            <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
              {t("Study.Verify.NewGames", {
                n: newGames.length,
                date: dateLabel(latestAnalyzed),
              })}
            </Alert>
            <DiagnosisRun games={newGames} onFinished={onFinished} />
          </>
        ) : (
          <Text size="sm" c="dimmed">
            {t("Study.Verify.NoNewGames")}
          </Text>
        )}

        {verifyGames.length === 0 ? (
          <Text c="dimmed">{t("Study.NeedDiagnosis")}</Text>
        ) : (
          <>
            {/* Data che divide i due periodi. */}
            <Divider label={t("Study.Verify.Periods")} labelPosition="left" />
            <Group align="flex-end">
              <SegmentedControl
                value={from ? "date" : "half"}
                onChange={(m) =>
                  setFrom(m === "half" ? null : (v?.reference ?? dayjs().format("YYYY.MM.DD")))
                }
                data={[
                  { value: "half", label: t("Study.Verify.Half") },
                  { value: "date", label: t("Study.Verify.FromDate") },
                ]}
              />
              {from && (
                <DateInput
                  w={200}
                  label={t("Study.Verify.Start")}
                  valueFormat="YYYY-MM-DD"
                  value={toDate(from)}
                  onChange={(d) => setFrom(fromDate(d) ?? from)}
                />
              )}
            </Group>
            {isLoading && <Loader size="sm" />}
            {v && (
              <>
                <Text size="sm">
                  {t("Study.Verify.Before")}: {period(v.before)} · {t("Study.Verify.After")}:{" "}
                  {period(v.after)}
                </Text>

                {/* Confronto generale */}
                <Table withTableBorder striped w="fit-content" miw={480}>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th />
                      <Table.Th ta="right">{t("Study.Verify.Before")}</Table.Th>
                      <Table.Th ta="right">{t("Study.Verify.After")}</Table.Th>
                      <Table.Th />
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {rows.map((r) => {
                      const diff = r.after - r.before;
                      const good = r.higherIsBetter ? diff > 0 : diff < 0;
                      return (
                        <Table.Tr key={r.label}>
                          <Table.Td>{r.label}</Table.Td>
                          <Table.Td ta="right">
                            {fmt1(r.before)}
                            {r.unit}
                          </Table.Td>
                          <Table.Td ta="right">
                            {fmt1(r.after)}
                            {r.unit}
                          </Table.Td>
                          <Table.Td>
                            {Math.abs(diff) >= 0.05 && v.after.overview.games > 0 && (
                              <Text size="sm" c={good ? "teal" : "red"}>
                                {diff > 0 ? "+" : "−"}
                                {fmt1(Math.abs(diff))}
                              </Text>
                            )}
                          </Table.Td>
                        </Table.Tr>
                      );
                    })}
                  </Table.Tbody>
                </Table>

                {/* Andamento a blocchi di partite */}
                {chartData.length > 1 && (
                  <>
                    <Divider label={t("Study.Verify.Trend")} labelPosition="left" />
                    <Text size="xs" c="dimmed">
                      {t("Study.Verify.TrendNote", {
                        n: v.blocks[0]?.overview.games ?? 0,
                      })}
                    </Text>
                    <Box h={220}>
                      <ResponsiveContainer width="100%" height="100%">
                        <LineChart data={chartData} margin={{ top: 8, right: 16, left: -16 }}>
                          <CartesianGrid
                            stroke="var(--mantine-color-default-border)"
                            vertical={false}
                          />
                          <XAxis dataKey="name" tick={{ fontSize: 11 }} />
                          <YAxis tick={{ fontSize: 11 }} />
                          <Tooltip />
                          <Legend />
                          <Line
                            name={t("Study.Verify.Score")}
                            dataKey="score"
                            stroke="var(--mantine-color-blue-6)"
                            dot={false}
                          />
                          <Line
                            name={t("Study.Verify.ErrorsPer100")}
                            dataKey="errors"
                            stroke="var(--mantine-color-red-6)"
                            dot={false}
                          />
                        </LineChart>
                      </ResponsiveContainer>
                    </Box>
                    {tracked.length > 0 && (
                      <Box h={220}>
                        <ResponsiveContainer width="100%" height="100%">
                          <LineChart data={chartData} margin={{ top: 8, right: 16, left: -16 }}>
                            <CartesianGrid
                              stroke="var(--mantine-color-default-border)"
                              vertical={false}
                            />
                            <XAxis dataKey="name" tick={{ fontSize: 11 }} />
                            <YAxis tick={{ fontSize: 11 }} />
                            <Tooltip />
                            <Legend />
                            {tracked.map((a, i) => (
                              <Line
                                key={a.key}
                                name={aspectTitle(a, t)}
                                dataKey={a.key}
                                stroke={COLORS[i]}
                                dot={false}
                              />
                            ))}
                          </LineChart>
                        </ResponsiveContainer>
                      </Box>
                    )}
                  </>
                )}

                {/* Punti deboli a confronto */}
                <Divider label={t("Study.Verify.Weaknesses")} labelPosition="left" />
                {v.aspects.length === 0 ? (
                  <Text c="dimmed">{t("Study.Report.NoWeaknesses")}</Text>
                ) : (
                  <Table withTableBorder striped>
                    <Table.Thead>
                      <Table.Tr>
                        <Table.Th>{t("Study.Report.Aspect")}</Table.Th>
                        <Table.Th ta="right">{t("Study.Verify.Before")}</Table.Th>
                        <Table.Th ta="right">{t("Study.Verify.After")}</Table.Th>
                        <Table.Th>{t("Study.Verify.Verdict")}</Table.Th>
                      </Table.Tr>
                    </Table.Thead>
                    <Table.Tbody>
                      {v.aspects.map((a) => {
                        const unit = a.family === "allowed" ? ` ${t("Study.Verify.Per100")}` : "%";
                        return (
                          <Table.Tr key={a.key}>
                            <Table.Td>
                              <Text size="sm">{aspectTitle(a, t)}</Text>
                              <Text size="xs" c="dimmed">
                                {t("Study.Verify.CostLine", {
                                  before: fmt1(per(a.before.cost, a.before.games, 1)),
                                  after: fmt1(per(a.after.cost, a.after.games, 1)),
                                })}
                              </Text>
                            </Table.Td>
                            <Table.Td ta="right">
                              {fmt1(trendRate(a, "before"))}
                              {unit}
                              <Text size="xs" c="dimmed">
                                {a.before.errors}/{a.before.occasions}
                              </Text>
                            </Table.Td>
                            <Table.Td ta="right">
                              {fmt1(trendRate(a, "after"))}
                              {unit}
                              <Text size="xs" c="dimmed">
                                {a.after.errors}/{a.after.occasions}
                              </Text>
                            </Table.Td>
                            <Table.Td>
                              <Group gap={4}>
                                <Badge color={VERDICT_COLOR[a.verdict] ?? "gray"} variant="light">
                                  {t(`Study.Verify.Verdicts.${a.verdict}`)}
                                </Badge>
                                {a.weakBefore && !a.weakAfter && (
                                  <Badge color="teal" variant="outline">
                                    {t("Study.Verify.NoLongerWeak")}
                                  </Badge>
                                )}
                                {!a.weakBefore && a.weakAfter && (
                                  <Badge color="red" variant="outline">
                                    {t("Study.Verify.NewWeak")}
                                  </Badge>
                                )}
                              </Group>
                            </Table.Td>
                          </Table.Tr>
                        );
                      })}
                    </Table.Tbody>
                  </Table>
                )}
                <Text size="xs" c="dimmed">
                  {t("Study.Verify.VerdictNote")}
                </Text>

                {/* Allenamento */}
                <Divider label={t("Study.Verify.Training")} labelPosition="left" />
                <Text size="sm">
                  {t("Study.Verify.TrainingLine", {
                    practiced: v.training.practiced,
                    exercises: v.training.exercises,
                    reviews: v.training.reviews,
                    correct: v.training.lastCorrect,
                    learned: v.training.learned,
                  })}
                </Text>

                {/* Commento dell'AI */}
                <Divider label={t("Study.Verify.Comment")} labelPosition="left" />
                {!ai && (
                  <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
                    {t("Coach.NoAi")}
                  </Alert>
                )}
                {v.explanation && (
                  <Paper bg="var(--mantine-color-default-hover)" p="sm">
                    <Text size="sm" style={{ whiteSpace: "pre-wrap" }}>
                      {v.explanation}
                    </Text>
                  </Paper>
                )}
                {busy === "verify" && (
                  <Group gap="xs">
                    <Loader size="xs" />
                    <Text size="sm" c="dimmed">
                      {t("Study.Lesson.Writing")}
                    </Text>
                  </Group>
                )}
                {errors.verify && (
                  <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
                    {errors.verify}
                  </Alert>
                )}
                <Group>
                  <Button
                    size="xs"
                    variant={v.explanation ? "subtle" : "light"}
                    leftSection={
                      v.explanation ? <IconReload size="0.9rem" /> : <IconSparkles size="0.9rem" />
                    }
                    disabled={!ai || busy !== null || v.after.overview.games === 0}
                    onClick={() =>
                      ai &&
                      run(
                        "verify",
                        () => commands.studyVerifyExplain(v, aiSettings(ai)),
                        () => mutate(),
                      )
                    }
                  >
                    {v.explanation ? t("Study.Report.Regenerate") : t("Study.Verify.Explain")}
                  </Button>
                </Group>
              </>
            )}
          </>
        )}
      </Stack>
    </Paper>
  );
}
