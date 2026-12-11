// Fork (sezione web): mosse della linea principale, da toccare per andarci. I simboli del report
// (?! ? ?? ! !!) hanno il loro colore; la mossa corrente è evidenziata e resta visibile. Fuori
// dalla linea principale (mosse provate o varianti del PGN) VariationLine mostra la variante.
import { Box, Text, UnstyledButton } from "@mantine/core";
import { useContext, useEffect, useMemo, useRef } from "react";
import { useStore } from "zustand";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import { ANNOTATION_INFO, isBasicAnnotation } from "@/utils/annotation";
import { getNodeAtPath, type TreeNode } from "@/utils/treeReducer";

export default function MoveList() {
  const store = useContext(TreeStateContext)!;
  const root = useStore(store, (s) => s.root);
  const position = useStore(store, (s) => s.position);
  const goToMove = useStore(store, (s) => s.goToMove);
  const current = useRef<HTMLButtonElement>(null);

  const nodes = useMemo(() => {
    const list: TreeNode[] = [];
    let node = root;
    while (node.children.length > 0) {
      node = node.children[0];
      list.push(node);
    }
    return list;
  }, [root]);

  // Solo la linea principale: la posizione corrente è l'indice della mossa (0 = inizio). In una
  // variante si segna la mossa da cui parte.
  const branch = position.findIndex((i) => i !== 0);
  const onMainline = branch === -1;
  const index = onMainline ? position.length : branch;

  // Scorre solo l'elenco delle mosse (scrollIntoView sposterebbe anche la pagina e la
  // scacchiera uscirebbe dallo schermo del telefono).
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const list = box.current;
    const move = current.current;
    if (!list || !move) return;
    // Con position: relative la mossa si misura dall'inizio dell'elenco.
    const top = move.offsetTop;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (top + move.offsetHeight > list.scrollTop + list.clientHeight)
      list.scrollTop = top + move.offsetHeight - list.clientHeight;
  }, [index]);

  return (
    <Box
      ref={box}
      style={{
        position: "relative",
        maxHeight: 180,
        overflowY: "auto",
        lineHeight: 1.9,
        fontSize: "var(--mantine-font-size-sm)",
      }}
    >
      {nodes.map((n, i) => (
        <MoveToken
          key={i}
          node={n}
          first={i === 0}
          active={i + 1 === index ? (onMainline ? "current" : "branch") : null}
          buttonRef={i + 1 === index ? current : undefined}
          onClick={() => goToMove(Array(i + 1).fill(0))}
        />
      ))}
    </Box>
  );
}

function MoveToken({
  node,
  first,
  active,
  buttonRef,
  onClick,
}: {
  node: TreeNode;
  first: boolean;
  /** "current": la mossa sulla scacchiera; "branch": la mossa da cui parte la variante. */
  active: "current" | "branch" | null;
  buttonRef?: React.Ref<HTMLButtonElement>;
  onClick: () => void;
}) {
  const white = node.halfMoves % 2 === 1;
  const annotation = node.annotations.find((a) => isBasicAnnotation(a));
  const color = annotation ? ANNOTATION_INFO[annotation].color : undefined;
  return (
    <span>
      {(white || first) && (
        <Text span c="dimmed" size="sm" mr={4}>
          {Math.ceil(node.halfMoves / 2)}
          {white ? "." : "..."}
        </Text>
      )}
      <UnstyledButton
        ref={buttonRef}
        onClick={onClick}
        px={4}
        mr={4}
        style={{
          borderRadius: 4,
          fontWeight: annotation ? 600 : 400,
          color: color ? `var(--mantine-color-${color}-5)` : undefined,
          background: active === "current" ? "var(--mantine-color-blue-8)" : undefined,
          outline: active === "branch" ? "1px solid var(--mantine-color-blue-5)" : undefined,
        }}
      >
        {node.san}
        {annotation ?? ""}
      </UnstyledButton>
    </span>
  );
}

/** Variante in cui si trova la scacchiera: dalla mossa che lascia la partita fino alla fine. */
export function VariationLine() {
  const store = useContext(TreeStateContext)!;
  const root = useStore(store, (s) => s.root);
  const position = useStore(store, (s) => s.position);
  const goToMove = useStore(store, (s) => s.goToMove);
  const branch = position.findIndex((i) => i !== 0);
  if (branch === -1) return null;

  const items: { node: TreeNode; path: number[] }[] = [];
  let path = position.slice(0, branch);
  let node = getNodeAtPath(root, path);
  for (const i of position.slice(branch)) {
    path = [...path, i];
    node = node.children[i];
    items.push({ node, path });
  }
  while (node.children.length > 0) {
    path = [...path, 0];
    node = node.children[0];
    items.push({ node, path });
  }
  const current = position.join(",");
  return (
    <Box style={{ lineHeight: 1.9, fontSize: "var(--mantine-font-size-sm)" }}>
      {items.map((item, i) => (
        <MoveToken
          key={item.path.join(",")}
          node={item.node}
          first={i === 0}
          active={item.path.join(",") === current ? "current" : null}
          onClick={() => goToMove(item.path)}
        />
      ))}
    </Box>
  );
}
