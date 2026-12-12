import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Crosshair,
  Maximize2,
  RefreshCw,
  Search,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { Button, GlassCard } from "../../components";
import type { GraphEdge, GraphNode, VaultGraph } from "../../lib/types";
import { useEditorStore } from "../../stores/editorStore";
import { useVaultStore } from "../../stores/vaultStore";

export interface GraphViewProps {
  onOpenNote?: (path: string) => void;
}

interface PositionedNode extends GraphNode {
  x: number;
  y: number;
  radius: number;
}

const SVG_WIDTH = 720;
const SVG_HEIGHT = 460;

function computeRadialLayout(
  nodes: GraphNode[],
  edges: GraphEdge[],
  centerPath?: string,
): PositionedNode[] {
  if (nodes.length === 0) return [];
  const cx = SVG_WIDTH / 2;
  const cy = SVG_HEIGHT / 2;

  if (nodes.length === 1) {
    const n = nodes[0];
    return [{ ...n, x: cx, y: cy, radius: 14 }];
  }

  const degreeMap = new Map<string, number>();
  for (const edge of edges) {
    degreeMap.set(edge.source, (degreeMap.get(edge.source) ?? 0) + 1);
    degreeMap.set(edge.target, (degreeMap.get(edge.target) ?? 0) + 1);
  }

  const sorted = [...nodes].sort((a, b) => {
    if (centerPath && a.id === centerPath) return -1;
    if (centerPath && b.id === centerPath) return 1;
    return (degreeMap.get(b.id) ?? b.degree ?? 0) - (degreeMap.get(a.id) ?? a.degree ?? 0);
  });

  const hasCenter = Boolean(centerPath && sorted[0]?.id === centerPath);
  const ringNodes = hasCenter ? sorted.slice(1) : sorted;
  const positioned: PositionedNode[] = [];

  if (hasCenter) {
    const center = sorted[0];
    positioned.push({
      ...center,
      x: cx,
      y: cy,
      radius: 15,
    });
  }

  const count = ringNodes.length;
  const ringCapacities = [8, 14, 22];
  ringNodes.forEach((node, idx) => {
    let ring = 0;
    let offset = idx;
    while (ring < ringCapacities.length && offset >= ringCapacities[ring]) {
      offset -= ringCapacities[ring];
      ring += 1;
    }
    const capacity =
      ring < ringCapacities.length
        ? Math.min(ringCapacities[ring], count - (idx - offset))
        : Math.max(1, count - (idx - offset));
    const phaseShift = ring % 2 === 1 ? Math.PI / Math.max(2, capacity) : 0;
    const angle = (offset / Math.max(1, capacity)) * Math.PI * 2 - Math.PI / 2 + phaseShift;
    const rx = 140 + ring * 92;
    const ry = 112 + ring * 72;
    const deg = node.degree || (degreeMap.get(node.id) ?? 0);

    positioned.push({
      ...node,
      x: Math.round(cx + Math.cos(angle) * rx),
      y: Math.round(cy + Math.sin(angle) * ry),
      radius: Math.min(16, 8 + Math.min(deg, 6)),
    });
  });

  return positioned;
}

export const GraphView: React.FC<GraphViewProps> = ({ onOpenNote }) => {
  const getGraph = useVaultStore((s) => s.getGraph);
  const activeTabPath = useEditorStore((s) => s.activeTabPath);
  const openDoc = useEditorStore((s) => s.openDoc);
  const resolveWikilinkTarget = useEditorStore((s) => s.resolveWikilinkTarget);

  const [graph, setGraph] = useState<VaultGraph>({ nodes: [], edges: [] });
  const [loading, setLoading] = useState(false);
  const [centerOnActive, setCenterOnActive] = useState(false);
  const [hoveredNodeId, setHoveredNodeId] = useState<string | null>(null);
  const [filterQuery, setFilterQuery] = useState("");
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const dragStartRef = useRef<{ x: number; y: number; panX: number; panY: number } | null>(
    null,
  );

  const clampZoom = (next: number) =>
    Math.min(2.4, Math.max(0.5, Number(next.toFixed(2))));

  const handleResetViewport = () => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
  };

  const loadGraph = useCallback(async () => {
    setLoading(true);
    try {
      const center = centerOnActive && activeTabPath ? activeTabPath : undefined;
      const result = await getGraph(center, center ? 2 : undefined);
      setGraph(result);
    } finally {
      setLoading(false);
    }
  }, [activeTabPath, centerOnActive, getGraph]);

  useEffect(() => {
    void loadGraph();
  }, [loadGraph]);

  const positionedNodes = useMemo(
    () =>
      computeRadialLayout(
        graph.nodes,
        graph.edges,
        centerOnActive && activeTabPath ? activeTabPath : undefined,
      ),
    [activeTabPath, centerOnActive, graph.edges, graph.nodes],
  );

  const nodeById = useMemo(() => {
    const map = new Map<string, PositionedNode>();
    for (const node of positionedNodes) {
      map.set(node.id, node);
    }
    return map;
  }, [positionedNodes]);

  const connectedToHovered = useMemo(() => {
    const set = new Set<string>();
    if (!hoveredNodeId) return set;
    set.add(hoveredNodeId);
    for (const edge of graph.edges) {
      if (edge.source === hoveredNodeId) set.add(edge.target);
      if (edge.target === hoveredNodeId) set.add(edge.source);
    }
    return set;
  }, [graph.edges, hoveredNodeId]);

  const hoveredNode = hoveredNodeId ? nodeById.get(hoveredNodeId) ?? null : null;
  const normalizedFilter = filterQuery.trim().toLowerCase();

  const handleOpenNode = async (node: PositionedNode) => {
    if (!node.id) return;
    if (node.id.toLowerCase().endsWith(".md")) {
      await openDoc(node.id);
      onOpenNote?.(node.id);
      return;
    }
    const resolved = await resolveWikilinkTarget(node.id);
    if (resolved) {
      onOpenNote?.(resolved);
    }
  };

  return (
    <div className="ambra-gallery-paper ambra-graph-view" data-testid="graph-view">
      <div className="ambra-graph-header">
        <div>
          <h1 className="ambra-paper-title">知识图谱</h1>
          <p className="ambra-muted-copy">
            共 {graph.nodes.length} 个节点 · {graph.edges.length} 条双向连接，悬停高亮邻接关系，点击打开笔记。
          </p>
        </div>
        <div className="ambra-graph-controls">
          <Button
            size="sm"
            variant={centerOnActive ? "primary" : "ghost"}
            icon={<Crosshair size={14} />}
            disabled={!activeTabPath}
            onClick={() => setCenterOnActive((v) => !v)}
          >
            局部中心
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={<RefreshCw size={14} />}
            loading={loading}
            onClick={() => void loadGraph()}
          >
            刷新图谱
          </Button>
        </div>
      </div>

      <div className="ambra-graph-toolbar">
        <div className="ambra-search-input-wrap ambra-graph-filter-wrap">
          <Search size={14} className="ambra-search-icon" />
          <input
            type="text"
            className="ambra-input ambra-input--sm"
            aria-label="筛选图谱节点"
            placeholder="筛选图谱节点名称或路径..."
            value={filterQuery}
            onChange={(e) => setFilterQuery(e.target.value)}
          />
        </div>
        <div className="ambra-graph-zoom-bar" role="group" aria-label="图谱缩放控制">
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="缩小图谱"
            onClick={() => setZoom((z) => clampZoom(z - 0.2))}
          >
            <ZoomOut size={14} />
          </button>
          <span className="ambra-graph-zoom-label" data-testid="graph-zoom-label">
            {Math.round(zoom * 100)}%
          </span>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="放大图谱"
            onClick={() => setZoom((z) => clampZoom(z + 0.2))}
          >
            <ZoomIn size={14} />
          </button>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="重置图谱视角"
            title="重置缩放与平移"
            onClick={handleResetViewport}
          >
            <Maximize2 size={13} />
          </button>
        </div>
      </div>

      <GlassCard padding="sm" className="ambra-graph-canvas-card">
        {positionedNodes.length === 0 ? (
          <div className="ambra-graph-empty">
            {loading ? "正在加载图谱..." : "当前 Vault 暂无可展示的笔记节点。"}
          </div>
        ) : (
          <svg
            viewBox={`0 0 ${SVG_WIDTH} ${SVG_HEIGHT}`}
            className="ambra-graph-svg"
            data-testid="graph-svg"
            role="img"
            aria-label="Vault 知识图谱"
            onWheel={(e) => {
              e.preventDefault();
              const delta = e.deltaY < 0 ? 0.12 : -0.12;
              setZoom((z) => clampZoom(z + delta));
            }}
            onMouseDown={(e) => {
              if ((e.target as Element).closest(".ambra-graph-node")) return;
              dragStartRef.current = {
                x: e.clientX,
                y: e.clientY,
                panX: pan.x,
                panY: pan.y,
              };
            }}
            onMouseMove={(e) => {
              if (!dragStartRef.current) return;
              const dx = e.clientX - dragStartRef.current.x;
              const dy = e.clientY - dragStartRef.current.y;
              setPan({
                x: dragStartRef.current.panX + dx,
                y: dragStartRef.current.panY + dy,
              });
            }}
            onMouseUp={() => {
              dragStartRef.current = null;
            }}
            onMouseLeave={() => {
              dragStartRef.current = null;
            }}
          >
            <g
              transform={`translate(${SVG_WIDTH / 2 + pan.x}, ${SVG_HEIGHT / 2 + pan.y}) scale(${zoom}) translate(${-SVG_WIDTH / 2}, ${-SVG_HEIGHT / 2})`}
            >
              <g className="ambra-graph-edges">
                {graph.edges.map((edge, idx) => {
                  const src = nodeById.get(edge.source);
                  const dst = nodeById.get(edge.target);
                  if (!src || !dst) return null;
                  const isHighlighted =
                    hoveredNodeId !== null &&
                    (edge.source === hoveredNodeId || edge.target === hoveredNodeId);
                  const isDimmed = hoveredNodeId !== null && !isHighlighted;
                  return (
                    <line
                      key={`${edge.source}-${edge.target}-${idx}`}
                      x1={src.x}
                      y1={src.y}
                      x2={dst.x}
                      y2={dst.y}
                      className={`ambra-graph-edge${!edge.resolved ? " is-unresolved" : ""}${isHighlighted ? " is-highlighted" : ""}${isDimmed ? " is-dimmed" : ""}`}
                    />
                  );
                })}
              </g>
              <g className="ambra-graph-nodes">
                {positionedNodes.map((node) => {
                  const isActive = activeTabPath === node.id;
                  const matchesFilter =
                    !normalizedFilter ||
                    (node.label || node.id).toLowerCase().includes(normalizedFilter) ||
                    node.id.toLowerCase().includes(normalizedFilter);
                  const isNeighbor =
                    hoveredNodeId !== null && connectedToHovered.has(node.id);
                  const isDimmed =
                    (hoveredNodeId !== null && !isNeighbor) ||
                    (Boolean(normalizedFilter) && !matchesFilter);
                  return (
                    <g
                      key={node.id}
                      className={`ambra-graph-node${isActive ? " is-active" : ""}${isNeighbor || (Boolean(normalizedFilter) && matchesFilter) ? " is-highlighted" : ""}${isDimmed ? " is-dimmed" : ""}`}
                      transform={`translate(${node.x}, ${node.y})`}
                      data-node-id={node.id}
                      onMouseEnter={() => setHoveredNodeId(node.id)}
                      onMouseLeave={() => setHoveredNodeId(null)}
                      onClick={() => void handleOpenNode(node)}
                    >
                      <circle r={node.radius} />
                      <text y={node.radius + 14} textAnchor="middle">
                        {node.label || node.id}
                      </text>
                    </g>
                  );
                })}
              </g>
            </g>
          </svg>
        )}
      </GlassCard>

      {hoveredNode && (
        <div className="ambra-graph-hover-bar" data-testid="graph-hover-info">
          <strong>{hoveredNode.label || hoveredNode.id}</strong>
          <span>{hoveredNode.id}</span>
          <span>连接度 {hoveredNode.degree}</span>
        </div>
      )}
    </div>
  );
};
