import { Divider, Group, Loader, SimpleGrid, Stack, Table, Text } from "@mantine/core";
import { useTranslation } from "react-i18next";
import useSWR from "swr";
import { commands, type StudyGameKey } from "@/bindings";

// Diagnosi, punto 3 (fork): riquadro di controllo del dataset. Mostra i conteggi grezzi delle
// partite selezionate già classificate (categorie delle mosse e temi tattici), per verificare che
// i dati abbiano senso. Il rapporto con i punti deboli ordinati per costo è il punto 4.

const CATEGORIES = [
  { key: "best", label: "Coach.Category.Best" },
  { key: "excellent", label: "Coach.Category.Excellent" },
  { key: "good", label: "Coach.Category.Good" },
  { key: "inaccuracy", label: "Annotate.Dubious" },
  { key: "mistake", label: "Annotate.Mistake" },
  { key: "blunder", label: "Annotate.Blunder" },
] as const;

export default function DiagnosisDataset({
  games,
  classifying,
}: {
  /** Partite selezionate e già classificate. */
  games: StudyGameKey[];
  /** Classificazione in corso delle partite analizzate prima del punto 3. */
  classifying: boolean;
}) {
  const { t, i18n } = useTranslation();
  const fmt = (n: number) => n.toLocaleString(i18n.language);
  const signature = games.map((g) => `${g.db}#${g.id}`).join("|");
  const { data, isLoading } = useSWR(
    games.length > 0 ? ["study-dataset", signature] : null,
    async () => {
      const res = await commands.studyDataset(games);
      if (res.status === "error") throw new Error(res.error);
      return res.data;
    },
  );

  // Temi raggruppati: mancati, colti e subiti per ogni tema.
  const themes = new Map<string, { missed: number; found: number; allowed: number }>();
  for (const row of data?.byTheme ?? []) {
    const entry = themes.get(row.theme) ?? { missed: 0, found: 0, allowed: 0 };
    if (row.direction === "missed" || row.direction === "found" || row.direction === "allowed") {
      entry[row.direction] += row.count;
    }
    themes.set(row.theme, entry);
  }
  const themeRows = [...themes].sort(
    (a, b) => b[1].missed + b[1].allowed - (a[1].missed + a[1].allowed),
  );
  const categoryCount = (key: string) => data?.byCategory.find((c) => c.key === key)?.count ?? 0;
  const percent = (n: number) => (data?.moves ? `${Math.round((n / data.moves) * 100)}%` : "–");

  return (
    <Stack gap="sm">
      <Divider label={t("Study.Dataset.Title")} labelPosition="left" />
      {classifying && (
        <Group gap="xs">
          <Loader size="xs" />
          <Text size="sm" c="dimmed">
            {t("Study.Dataset.Classifying")}
          </Text>
        </Group>
      )}
      {games.length === 0 && !classifying && (
        <Text size="sm" c="dimmed">
          {t("Study.Dataset.Empty")}
        </Text>
      )}
      {isLoading && <Loader size="xs" />}
      {data && data.games > 0 && (
        <>
          <Text>
            {t("Study.Dataset.Summary", {
              games: fmt(data.games),
              moves: fmt(data.moves),
              errors: fmt(data.errors),
              thrown: fmt(data.thrown),
            })}
          </Text>
          <SimpleGrid cols={{ base: 1, md: 2 }} spacing="lg">
            <Table striped withTableBorder>
              <Table.Thead>
                <Table.Tr>
                  <Table.Th>{t("Study.Dataset.Category")}</Table.Th>
                  <Table.Th ta="right">{t("Study.Dataset.Moves")}</Table.Th>
                  <Table.Th ta="right">%</Table.Th>
                </Table.Tr>
              </Table.Thead>
              <Table.Tbody>
                {CATEGORIES.map(({ key, label }) => (
                  <Table.Tr key={key}>
                    <Table.Td>{t(label)}</Table.Td>
                    <Table.Td ta="right">{fmt(categoryCount(key))}</Table.Td>
                    <Table.Td ta="right">{percent(categoryCount(key))}</Table.Td>
                  </Table.Tr>
                ))}
              </Table.Tbody>
            </Table>
            <Table striped withTableBorder>
              <Table.Thead>
                <Table.Tr>
                  <Table.Th>{t("Study.Dataset.Theme")}</Table.Th>
                  <Table.Th ta="right">{t("Study.Dataset.Missed")}</Table.Th>
                  <Table.Th ta="right">{t("Study.Dataset.Found")}</Table.Th>
                  <Table.Th ta="right">{t("Study.Dataset.Allowed")}</Table.Th>
                </Table.Tr>
              </Table.Thead>
              <Table.Tbody>
                {themeRows.map(([theme, c]) => (
                  <Table.Tr key={theme}>
                    <Table.Td>{t(`Study.Theme.${theme}`, { defaultValue: theme })}</Table.Td>
                    <Table.Td ta="right">{fmt(c.missed)}</Table.Td>
                    <Table.Td ta="right">{fmt(c.found)}</Table.Td>
                    <Table.Td ta="right">{fmt(c.allowed)}</Table.Td>
                  </Table.Tr>
                ))}
                {themeRows.length === 0 && (
                  <Table.Tr>
                    <Table.Td colSpan={4}>
                      <Text size="sm" c="dimmed">
                        {t("Study.Dataset.NoThemes")}
                      </Text>
                    </Table.Td>
                  </Table.Tr>
                )}
              </Table.Tbody>
            </Table>
          </SimpleGrid>
          <Text size="xs" c="dimmed">
            {t("Study.Dataset.Note")}
          </Text>
        </>
      )}
    </Stack>
  );
}
