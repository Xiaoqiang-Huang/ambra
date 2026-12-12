import React, { useEffect, useRef, useState } from "react";
import type { L2D } from "l2d";
import type { PetEmotion, PetMotion } from "../../stores/petStore";
import { AmbraBuiltinAvatar } from "./AmbraBuiltinAvatar";

export interface Live2DCanvasProps {
  modelUrl: string;
  emotion: PetEmotion;
  motion: PetMotion;
  /** Model scale multiplier (1 = default framing). */
  scale?: number;
  onPatHead?: () => void;
  onPokeCheek?: () => void;
}

/**
 * Open-source `l2d` (`hacxy/l2d`, MIT) Cubism 2/3/4/5 WebGL Live2D renderer
 * with automatic offline / headless WebGL fallback to `AmbraBuiltinAvatar`.
 */
export const Live2DCanvas: React.FC<Live2DCanvasProps> = ({
  modelUrl,
  emotion,
  motion,
  scale = 1,
  onPatHead,
  onPokeCheek,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const instanceRef = useRef<L2D | null>(null);
  const onPatRef = useRef(onPatHead);
  const onPokeRef = useRef(onPokeCheek);
  onPatRef.current = onPatHead;
  onPokeRef.current = onPokeCheek;

  const [status, setStatus] = useState<"loading" | "ready" | "fallback">(
    "loading",
  );

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !modelUrl.trim()) {
      setStatus("fallback");
      return;
    }

    // JSDOM / non-WebGL environments gracefully fall back to Ambra-chan SVG
    const isJsdom =
      typeof navigator !== "undefined" && /jsdom/i.test(navigator.userAgent);
    let hasWebGl = false;
    if (!isJsdom) {
      try {
        hasWebGl = Boolean(
          canvas.getContext("webgl2") || canvas.getContext("webgl"),
        );
      } catch {
        hasWebGl = false;
      }
    }
    if (!hasWebGl) {
      setStatus("fallback");
      return;
    }

    let cancelled = false;
    let mountedL2d: L2D | null = null;
    setStatus("loading");

    void (async () => {
      try {
        const mod = await import("l2d");
        if (cancelled) return;
        const l2d = mod.init(canvas);
        mountedL2d = l2d;
        instanceRef.current = l2d;

        l2d.on("loaded", () => {
          if (!cancelled) {
            setStatus("ready");
          }
        });

        l2d.on("tap", (areaName: string) => {
          if (/head|hair|face/i.test(areaName)) {
            onPatRef.current?.();
          } else {
            onPokeRef.current?.();
          }
        });

        await l2d.load({
          path: modelUrl.trim(),
          scale: 0.14 * scale,
          logLevel: "error",
          volume: 0,
        });
      } catch {
        if (!cancelled) {
          setStatus("fallback");
        }
      }
    })();

    return () => {
      cancelled = true;
      try {
        mountedL2d?.destroy();
      } catch {
        // Ignore WebGL teardown errors
      }
      instanceRef.current = null;
    };
  }, [modelUrl, scale]);

  useEffect(() => {
    const inst = instanceRef.current;
    if (!inst || status !== "ready") return;
    try {
      inst.setExpression();
    } catch {
      // Optional model expression
    }
  }, [emotion, motion, status]);

  return (
    <div className="ambra-live2d-host" data-testid="ambra-live2d-host">
      <canvas
        ref={canvasRef}
        width={220}
        height={240}
        className="ambra-live2d-canvas"
        style={{ display: status === "ready" ? "block" : "none" }}
        onClick={() => onPatHead?.()}
      />
      {status !== "ready" && (
        <div className="ambra-live2d-fallback">
          <AmbraBuiltinAvatar
            emotion={emotion}
            motion={motion}
            onPatHead={onPatHead}
            onPokeCheek={onPokeCheek}
          />
          <span className="ambra-live2d-status-tag">
            {status === "loading" ? "Live2D 加载中…" : "离线立绘守护中"}
          </span>
        </div>
      )}
    </div>
  );
};
