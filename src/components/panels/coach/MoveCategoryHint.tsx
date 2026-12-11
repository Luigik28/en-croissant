import { Box, Center } from "@mantine/core";
import {
  type Icon,
  IconBookFilled,
  IconCheck,
  IconStarFilled,
  IconThumbUpFilled,
} from "@tabler/icons-react";
import type { Color, Square } from "chessops";
import { useAtomValue } from "jotai";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import AnnotationHint from "@/components/boards/AnnotationHint";
import { currentTabAtom } from "@/state/atoms";
import { squareToCoordinates } from "@/utils/chessops";
import {
  CATEGORY_INFO,
  categoryStyle,
  isNewCategory,
  type MoveCategory,
  type NewCategory,
} from "./moveCategory";

const ICONS: Record<NewCategory, Icon> = {
  book: IconBookFilled,
  best: IconStarFilled,
  excellent: IconThumbUpFilled,
  good: IconCheck,
};

// Icona della categoria della mossa (fork) sulla casa d'arrivo del pezzo mosso, nello stesso
// punto e con la stessa forma dei simboli delle annotazioni (AnnotationHint).
// Board.tsx la mostra quando la mossa non ha annotazioni o ha solo la "N" (novità): in quel caso
// si vede la "N" con il colore della categoria e, al passaggio del mouse, il nome di entrambe.
// La categoria arriva da Board.tsx (useMoveReview), che la usa anche per la freccia.
export default function MoveCategoryHint({
  square,
  orientation,
  category,
  novelty = false,
  offset = "2.5rem",
}: {
  square: Square;
  orientation: Color;
  category: MoveCategory | null;
  novelty?: boolean;
  /** Spazio a sinistra della scacchiera (la barra di valutazione del desktop). */
  offset?: string;
}) {
  const { t } = useTranslation();
  const tab = useAtomValue(currentTabAtom);
  // Contro il motore non si danno suggerimenti durante la partita.
  if (tab?.type === "play") return null;

  // Stesso contenitore che Board.tsx usa intorno ad AnnotationHint; non intercetta i clic sulla
  // scacchiera, tranne sul cerchietto (per il nome della categoria al passaggio del mouse).
  const wrap = (content: ReactNode) => (
    <Box pl={offset} w="100%" h="100%" pos="absolute" style={{ pointerEvents: "none" }}>
      <Box pos="relative" w="100%" h="100%">
        {content}
      </Box>
    </Box>
  );

  if (novelty) {
    const style = category ? categoryStyle(category) : null;
    return wrap(
      <AnnotationHint
        square={square}
        annotation="N"
        orientation={orientation}
        color={style?.color}
        title={
          style ? `${t("Annotate.Novelty")} · ${t(style.translationKey)}` : t("Annotate.Novelty")
        }
      />,
    );
  }
  if (!category) return null;

  // ?!, ? e ?? ricavati dalle valutazioni: stesso simbolo delle annotazioni.
  if (!isNewCategory(category)) {
    return wrap(<AnnotationHint square={square} annotation={category} orientation={orientation} />);
  }

  const { file, rank } = squareToCoordinates(square, orientation);
  const { color, translationKey } = CATEGORY_INFO[category];
  const CategoryIcon = ICONS[category];
  return wrap(
    <Box
      style={{
        position: "absolute",
        width: "12.5%",
        height: "12.5%",
        left: `${(file - 1) * 12.5}%`,
        bottom: `${(rank - 1) * 12.5}%`,
      }}
    >
      <Box pl="90%">
        <Center
          title={t(translationKey)}
          w="45%"
          h="45%"
          pos="absolute"
          style={{
            transform: "translateY(-40%) translateX(-50%)",
            zIndex: 100,
            borderRadius: "50%",
            backgroundColor: color,
            boxShadow: "0 1px 0 rgba(0, 0, 0, 0.3)",
            pointerEvents: "auto",
          }}
        >
          <CategoryIcon color="white" size="62%" stroke={category === "good" ? 3 : 2} />
        </Center>
      </Box>
    </Box>,
  );
}
