import {
  Anchor,
  Center,
  Group,
  Paper,
  ScrollArea,
  Select,
  Stack,
  Stepper,
  Text,
  ThemeIcon,
  Title,
} from "@mantine/core";
import {
  IconChartLine,
  IconSchool,
  IconSparkles,
  IconStethoscope,
  IconTarget,
  IconUser,
} from "@tabler/icons-react";
import { Link } from "@tanstack/react-router";
import { useAtom, useAtomValue } from "jotai";
import { useTranslation } from "react-i18next";
import { sessionsAtom } from "@/state/atoms";
import DiagnosisSelection from "./DiagnosisSelection";
import ExercisePanel from "./ExercisePanel";
import LessonPanel from "./LessonPanel";
import VerifyPanel from "./VerifyPanel";
import { studySettingsAtom, studyUsers } from "./selection";
import { useStudySelection } from "./useStudySelection";

// Pagina "Piano di studi" (fork), nella barra a sinistra sotto "Scacchiera".
// Si sceglie l'utente (tra quelli della sezione Utente), poi si segue il ciclo di allenamento
// Diagnosi → Lezione → Esercizio → Verifica: i passi si scelgono dalla barra in alto (il passo
// resta salvato). Diagnosi, Lezione ed Esercizio usano le partite selezionate nella Diagnosi e già
// analizzate; la Verifica tutte le partite analizzate (useStudySelection).
const STEPS = [
  { key: "Diagnosis", icon: IconStethoscope },
  { key: "Lesson", icon: IconSchool },
  { key: "Exercise", icon: IconTarget },
  { key: "Check", icon: IconChartLine },
] as const;

export default function StudyPage() {
  const { t } = useTranslation();
  const sessions = useAtomValue(sessionsAtom);
  const [settings, setSettings] = useAtom(studySettingsAtom);
  const users = studyUsers(sessions);
  // Utente salvato se esiste ancora, altrimenti il primo.
  const user = users.find((u) => u.name === settings.user) ?? users[0];
  const selection = useStudySelection(user, settings);
  const step = settings.step ?? 0;
  const setStep = (i: number) => setSettings((s) => ({ ...s, step: i }));

  return (
    <Stack h="100%">
      <Group justify="space-between" align="center" py="sm" px="lg">
        <Title>{t("Study.Title")}</Title>
        {users.length > 0 && (
          <Select
            w={260}
            leftSection={<IconUser size="1rem" />}
            aria-label={t("Study.User")}
            allowDeselect={false}
            data={users.map((u) => u.name)}
            value={user?.name ?? null}
            onChange={(v) => v && setSettings((s) => ({ ...s, user: v }))}
          />
        )}
      </Group>
      <ScrollArea flex={1} px="md" pb="md">
        <Stack>
          <Paper withBorder style={{ borderWidth: 2 }} p="md">
            <Stepper active={step} onStepClick={setStep} size="sm">
              {STEPS.map(({ key, icon: Icon }, i) => (
                <Stepper.Step
                  key={key}
                  icon={<Icon size="1.1rem" />}
                  label={t(`Study.Step.${key}`)}
                  description={
                    i === 0
                      ? t("Study.Games", { n: selection.datasetGames.length })
                      : i === 3
                        ? t("Study.Games", { n: selection.verifyGames.length })
                        : t("Study.Available")
                  }
                />
              ))}
            </Stepper>
          </Paper>

          {user && step === 0 && <DiagnosisSelection key={user.name} selection={selection} />}
          {user && step === 1 && (
            <LessonPanel games={selection.datasetGames} playerOf={selection.playerOf} />
          )}
          {user && step === 2 && (
            <ExercisePanel games={selection.datasetGames} playerOf={selection.playerOf} />
          )}
          {user && step === 3 && <VerifyPanel selection={selection} />}
          {!user && (
            <Paper withBorder style={{ borderWidth: 2 }} p="xl">
              <Center>
                <Stack align="center" gap="sm">
                  <ThemeIcon size={80} radius="100%" variant="light">
                    <IconSparkles size={40} />
                  </ThemeIcon>
                  <Text fw={500} size="lg" ta="center">
                    {t("Study.NoUsers")}
                  </Text>
                  <Anchor component={Link} to="/accounts">
                    {t("Study.GoToAccounts")}
                  </Anchor>
                </Stack>
              </Center>
            </Paper>
          )}
        </Stack>
      </ScrollArea>
    </Stack>
  );
}
