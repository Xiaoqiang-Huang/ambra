import React, { useEffect, useState } from "react";
import { FileText, Search, X } from "lucide-react";
import { Button, GlassCard } from "../../components";
import type { SearchHit, SearchMode } from "../../lib/types";
import { useEditorStore } from "../../stores/editorStore";
import { useVaultStore } from "../../stores/vaultStore";

export interface GlobalSearchProps {
  onOpenNote?: (path: string) => void;
  initialQuery?: string;
}

const MODE_LABELS: { id: SearchMode; label: string }[] = [
  { id: "hybrid", label: "混合 (Hybrid)" },
  { id: "fts", label: "全文 (FTS5)" },
  { id: "vector", label: "语义 (Vector)" },
];

function renderHighlightedSnippet(snippet: string, query: string): React.ReactNode {
  const tokens = query
    .trim()
    .split(/\s+/)
    .filter((t) => t.length > 0);
  if (tokens.length === 0) return snippet;

  const escaped = tokens.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const regex = new RegExp(`(${escaped.join("|")})`, "gi");
  const parts = snippet.split(regex);

  return parts.map((part, idx) =>
    idx % 2 === 1 ? (
      <mark key={idx} className="ambra-search-mark">
        {part}
      </mark>
    ) : (
      <React.Fragment key={idx}>{part}</React.Fragment>
    ),
  );
}

export const GlobalSearch: React.FC<GlobalSearchProps> = ({
  onOpenNote,
  initialQuery,
}) => {
  const searchHybrid = useVaultStore((s) => s.searchHybrid);
  const openDoc = useEditorStore((s) => s.openDoc);

  const [query, setQuery] = useState(initialQuery ?? "");
  const [mode, setMode] = useState<SearchMode>("hybrid");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [searching, setSearching] = useState(false);
  const [hasSearched, setHasSearched] = useState(false);

  const runSearch = async (targetQuery = query, targetMode = mode) => {
    const trimmed = targetQuery.trim();
    if (!trimmed) {
      setHits([]);
      setHasSearched(false);
      return;
    }
    setSearching(true);
    try {
      const results = await searchHybrid(trimmed, 20, targetMode);
      setHits(results);
      setHasSearched(true);
    } finally {
      setSearching(false);
    }
  };

  useEffect(() => {
    if (initialQuery && initialQuery.trim()) {
      setQuery(initialQuery);
      void runSearch(initialQuery, mode);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialQuery]);

  const handleOpenHit = async (docPath: string) => {
    await openDoc(docPath);
    onOpenNote?.(docPath);
  };

  return (
    <div className="ambra-gallery-paper ambra-global-search" data-testid="global-search">
      <div className="ambra-search-header">
        <div>
          <h1 className="ambra-paper-title">混合检索 (Ctrl+Shift+F)</h1>
          <p className="ambra-muted-copy">
            结合 FTS5 关键词匹配与本地/云端向量语义检索，离线时自动降级为 FTS5。
          </p>
        </div>
      </div>

      <form
        className="ambra-search-bar"
        onSubmit={(e) => {
          e.preventDefault();
          void runSearch();
        }}
      >
        <div className="ambra-search-input-wrap">
          <Search size={16} className="ambra-search-icon" />
          <input
            type="text"
            className="ambra-input"
            aria-label="全局检索关键词"
            placeholder="输入关键词、概念或笔记片段..."
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {query && (
            <button
              type="button"
              className="ambra-search-clear-btn"
              aria-label="清空检索词"
              onClick={() => {
                setQuery("");
                setHits([]);
                setHasSearched(false);
              }}
            >
              <X size={13} />
            </button>
          )}
        </div>
        <Button type="submit" variant="primary" loading={searching}>
          搜索
        </Button>
      </form>

      <div className="ambra-search-modes" role="radiogroup" aria-label="检索模式">
        {MODE_LABELS.map((item) => (
          <button
            key={item.id}
            type="button"
            role="radio"
            aria-checked={mode === item.id}
            className={`ambra-mode-pill${mode === item.id ? " is-active" : ""}`}
            onClick={() => {
              setMode(item.id);
              if (query.trim()) {
                void runSearch(query, item.id);
              }
            }}
          >
            {item.label}
          </button>
        ))}
      </div>

      <div className="ambra-search-results">
        {hasSearched && hits.length === 0 && !searching && (
          <p className="ambra-muted-copy">未找到匹配结果，请尝试切换检索词或模式。</p>
        )}

        {hits.map((hit, idx) => (
          <GlassCard
            key={`${hit.docPath}-${hit.heading}-${idx}`}
            interactive
            padding="sm"
            className="ambra-search-hit-card"
          >
            <button
              type="button"
              className="ambra-search-hit-btn"
              onClick={() => void handleOpenHit(hit.docPath)}
            >
              <div className="ambra-search-hit-top">
                <span className="ambra-search-hit-title">
                  <FileText size={14} />
                  <strong>{hit.title || hit.docPath}</strong>
                </span>
                <span className="ambra-chip" data-testid="search-match-badge">
                  {hit.matchSource}
                </span>
              </div>
              <div className="ambra-search-hit-meta">
                <span>{hit.docPath}</span>
                {hit.heading && <span>· {hit.heading}</span>}
              </div>
              <p className="ambra-search-hit-snippet">
                {renderHighlightedSnippet(hit.snippet, query)}
              </p>
            </button>
          </GlassCard>
        ))}
      </div>
    </div>
  );
};
