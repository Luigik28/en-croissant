import { Anchor, SegmentedControl, Stack, Text } from "@mantine/core";
import { Link } from "@tanstack/react-router";
import { useAtom } from "jotai";
import { useTranslation } from "react-i18next";
import { coachConfigAtom } from "./coach";

// Impostazioni della scheda Coach (fork): solo il livello delle spiegazioni.
// Fornitore, indirizzo, chiave e modello dell'AI sono nella pagina "Intelligenza artificiale"
// (barra a sinistra); motore e tempo di Stockfish nella finestra del report.
function CoachSettings() {
  const { t } = useTranslation();
  const [config, setConfig] = useAtom(coachConfigAtom);

  return (
    <Stack gap="xs">
      <Text size="xs" fw={500}>
        {t("Coach.Settings.Level")}
      </Text>
      <SegmentedControl
        size="xs"
        value={config.level}
        onChange={(v) => setConfig({ ...config, level: v as "beginner" | "advanced" })}
        data={[
          { value: "beginner", label: t("Coach.Settings.Beginner") },
          { value: "advanced", label: t("Coach.Settings.Advanced") },
        ]}
      />
      <Anchor component={Link} to="/ai" size="xs">
        {t("Coach.Settings.AiLink")}
      </Anchor>
    </Stack>
  );
}

export default CoachSettings;
