import {
  Alert,
  Checkbox,
  Chip,
  Divider,
  Group,
  Loader,
  NumberInput,
  Paper,
  SegmentedControl,
  Stack,
  Text,
  Title,
} from "@mantine/core";
import { DateInput } from "@mantine/dates";
import { IconAlertCircle } from "@tabler/icons-react";
import dayjs from "dayjs";
import { useAtom } from "jotai";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import useSWR from "swr";
import { getDatabases, type SuccessDatabaseInfo } from "@/utils/db";
import {
  estimate,
  loadUserGames,
  oldestDate,
  SPEEDS,
  type StudyFilters,
  type StudyUser,
  selectGames,
  speedCounts,
  studySettingsAtom,
  userDatabases,
} from "./selection";

// Diagnosi, punto 1 (fork): scelta delle partite da analizzare con il contatore dal vivo.
// Le partite dell'utente si caricano una volta sola (solo data, cadenza e lunghezza); filtri,
// conteggi e stima si ricalcolano in memoria a ogni modifica.
export default function DiagnosisSelection({ user }: { user: StudyUser }) {
  const { t, i18n } = useTranslation();
  const [settings, setSettings] = useAtom(studySettingsAtom);
  const filters = settings.filters;
  const setFilters = (patch: Partial<StudyFilters>) =>
    setSettings((s) => ({ ...s, filters: { ...s.filters, ...patch } }));

  // Database dell'utente e sue partite. La chiave cambia con l'utente: si ricarica solo allora.
  const { data, error, isLoading } = useSWR(["study-games", user.name], async () => {
    const dbs = (await getDatabases()).filter(
      (db): db is SuccessDatabaseInfo => db.type === "success",
    );
    const sources = userDatabases(user, dbs);
    return { sources, games: await loadUserGames(sources) };
  });

  const games = useMemo(() => data?.games ?? [], [data]);
  const selected = useMemo(() => selectGames(games, filters), [games, filters]);
  const counts = useMemo(() => speedCounts(games, filters), [games, filters]);
  const { positions, seconds } = estimate(selected);
  const oldest = oldestDate(selected);
  const perDb = (file: string) => games.filter((g) => g.db === file).length;
  const fmt = (n: number) => n.toLocaleString(i18n.language);
  const duration =
    seconds < 3600
      ? t("Study.Selection.Minutes", { m: Math.max(1, Math.round(seconds / 60)) })
      : t("Study.Selection.Hours", {
          h: Math.floor(seconds / 3600),
          m: Math.round((seconds % 3600) / 60),
        });

  const toDate = (d: string | null) => (d ? dayjs(d, "YYYY.MM.DD").toDate() : null);
  const fromDate = (v: unknown) => (v ? dayjs(v as string | Date).format("YYYY.MM.DD") : null);

  return (
    <Paper withBorder style={{ borderWidth: 2 }} p="md">
      <Stack>
        <div>
          <Title order={3}>{t("Study.Selection.Title")}</Title>
          <Text size="sm" c="dimmed">
            {t("Study.Step.DiagnosisDesc")}
          </Text>
        </div>

        {isLoading && (
          <Group gap="xs">
            <Loader size="xs" />
            <Text size="sm" c="dimmed">
              {t("Study.Selection.Loading")}
            </Text>
          </Group>
        )}
        {error && (
          <Alert color="red" icon={<IconAlertCircle size="1rem" />}>
            {String(error)}
          </Alert>
        )}
        {data && data.sources.length === 0 && (
          <Alert color="yellow" icon={<IconAlertCircle size="1rem" />}>
            {t("Study.Selection.NoDatabases")}
          </Alert>
        )}

        {data && data.sources.length > 0 && (
          <>
            <Divider label={t("Study.Selection.Databases")} labelPosition="left" />
            <Group>
              {data.sources.map(({ db }) => (
                <Checkbox
                  key={db.file}
                  label={`${db.title} (${fmt(perDb(db.file))})`}
                  checked={!filters.excludedDbs.includes(db.file)}
                  onChange={(e) =>
                    setFilters({
                      excludedDbs: e.currentTarget.checked
                        ? filters.excludedDbs.filter((f) => f !== db.file)
                        : [...filters.excludedDbs, db.file],
                    })
                  }
                />
              ))}
            </Group>

            <Divider label={t("Study.Selection.Speed")} labelPosition="left" />
            <Chip.Group
              multiple
              value={filters.speeds}
              onChange={(v) => setFilters({ speeds: v as StudyFilters["speeds"] })}
            >
              <Group gap="xs">
                {SPEEDS.map((s) => (
                  <Chip key={s} value={s} disabled={counts[s] === 0}>
                    {t(`Study.Speed.${s}`)} · {fmt(counts[s])}
                  </Chip>
                ))}
              </Group>
            </Chip.Group>

            <Divider label={t("Study.Selection.Period")} labelPosition="left" />
            <SegmentedControl
              w="fit-content"
              value={filters.period}
              onChange={(v) => setFilters({ period: v as StudyFilters["period"] })}
              data={[
                { value: "all", label: t("Study.Selection.All") },
                { value: "last", label: t("Study.Selection.Last") },
                { value: "range", label: t("Study.Selection.Range") },
              ]}
            />
            {filters.period === "last" && (
              <Group align="flex-end">
                <NumberInput
                  w={200}
                  label={t("Study.Selection.LastCount")}
                  min={1}
                  value={filters.last}
                  onChange={(v) => setFilters({ last: Math.max(1, Number(v) || 1) })}
                />
                {/* Fin dove arrivano le ultime N partite: data della più vecchia selezionata. */}
                {oldest && (
                  <Text c="dimmed" pb={6}>
                    {t("Study.Selection.OldestGame", {
                      date: dayjs(oldest, "YYYY.MM.DD").toDate().toLocaleDateString(i18n.language, {
                        day: "numeric",
                        month: "long",
                        year: "numeric",
                      }),
                    })}
                  </Text>
                )}
              </Group>
            )}
            {filters.period === "range" && (
              <Group>
                <DateInput
                  w={200}
                  label={t("Common.From")}
                  placeholder="YYYY-MM-DD"
                  valueFormat="YYYY-MM-DD"
                  clearable
                  maxDate={toDate(filters.to) ?? undefined}
                  value={toDate(filters.from)}
                  onChange={(v) => setFilters({ from: fromDate(v) })}
                />
                <DateInput
                  w={200}
                  label={t("Common.To")}
                  placeholder="YYYY-MM-DD"
                  valueFormat="YYYY-MM-DD"
                  clearable
                  minDate={toDate(filters.from) ?? undefined}
                  value={toDate(filters.to)}
                  onChange={(v) => setFilters({ to: fromDate(v) })}
                />
              </Group>
            )}

            <Divider />
            {/* Riepilogo dal vivo */}
            <Stack gap={4}>
              <Group gap="xs" align="baseline">
                <Text fz={36} fw={700} lh={1}>
                  {fmt(selected.length)}
                </Text>
                <Text size="lg">{t("Study.Selection.Games")}</Text>
              </Group>
              <Text c="dimmed">
                {t("Study.Selection.Estimate", { positions: fmt(positions), time: duration })}
              </Text>
              <Text size="xs" c="dimmed">
                {t("Study.Selection.EstimateNote")}
              </Text>
            </Stack>
          </>
        )}
      </Stack>
    </Paper>
  );
}
