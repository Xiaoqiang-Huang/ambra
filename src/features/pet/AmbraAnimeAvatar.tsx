import React, { useEffect, useRef, useState } from "react";
import type { PetEmotion, PetMotion } from "../../stores/petStore";

export interface AmbraAnimeAvatarProps {
  emotion: PetEmotion;
  motion: PetMotion;
  onPatHead?: () => void;
  onPokeCheek?: () => void;
}

interface FloatingParticle {
  id: number;
  symbol: string;
  x: number;
  y: number;
}

export const AmbraAnimeAvatar: React.FC<AmbraAnimeAvatarProps> = ({
  emotion,
  motion,
  onPatHead,
  onPokeCheek,
}) => {
  const svgRef = useRef<SVGSVGElement | null>(null);
  const [look, setLook] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [blinking, setBlinking] = useState(false);
  const [particles, setParticles] = useState<FloatingParticle[]>([]);
  const seqRef = useRef(0);

  useEffect(() => {
    const handlePointerMove = (e: MouseEvent) => {
      const el = svgRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) return;
      const cx = rect.left + rect.width / 2;
      const cy = rect.top + rect.height * 0.46;
      const nx = Math.max(-1, Math.min(1, (e.clientX - cx) / 180));
      const ny = Math.max(-1, Math.min(1, (e.clientY - cy) / 160));
      setLook({ x: nx, y: ny });
    };
    window.addEventListener("mousemove", handlePointerMove, { passive: true });
    return () => window.removeEventListener("mousemove", handlePointerMove);
  }, []);

  useEffect(() => {
    const interval = window.setInterval(() => {
      setBlinking(true);
      window.setTimeout(() => setBlinking(false), 140);
    }, 3900);
    return () => window.clearInterval(interval);
  }, []);

  const spawnParticle = (symbol: string, x: number, y: number) => {
    seqRef.current += 1;
    const id = seqRef.current;
    setParticles((prev) => [...prev.slice(-4), { id, symbol, x, y }]);
    window.setTimeout(() => {
      setParticles((prev) => prev.filter((p) => p.id !== id));
    }, 850);
  };

  const pupilDx = look.x * 3.2;
  const pupilDy = look.y * 2.4;
  const headTx = look.x * 2.2;
  const headTy = look.y * 1.5;

  const isClosedHappy = emotion === "happy";
  const isShy = emotion === "shy";
  const isSleepy = emotion === "sleepy";
  const showBlush = isClosedHappy || isShy || emotion === "focus";

  return (
    <div
      className={`ambra-pet-avatar-stage is-motion-${motion}`}
      data-testid="ambra-anime-avatar"
      data-emotion={emotion}
    >
      {particles.map((p) => (
        <span
          key={p.id}
          className="ambra-pet-particle"
          style={{ left: `${p.x}%`, top: `${p.y}%` }}
          aria-hidden="true"
        >
          {p.symbol}
        </span>
      ))}

      <svg
        ref={svgRef}
        viewBox="0 0 160 176"
        className="ambra-pet-svg"
        role="img"
        aria-label="琥珀酱动漫桌宠立绘"
      >
        <defs>
          <linearGradient id="ambraHairGrad" x1="0" y1="0" x2="0.2" y2="1">
            <stop offset="0%" stopColor="#FFE1A8" />
            <stop offset="48%" stopColor="#F5A952" />
            <stop offset="100%" stopColor="#C96D28" />
          </linearGradient>
          <linearGradient id="ambraHairBack" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#E48F3B" />
            <stop offset="100%" stopColor="#9C4D18" />
          </linearGradient>
          <linearGradient id="ambraIrisGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#6D284F" />
            <stop offset="52%" stopColor="#E45C92" />
            <stop offset="100%" stopColor="#FFB85C" />
          </linearGradient>
          <linearGradient id="ambraCardigan" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor="#FFF7FB" />
            <stop offset="100%" stopColor="#FCE4F0" />
          </linearGradient>
          <radialGradient id="ambraBlush" cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#FF6B9E" stopOpacity="0.6" />
            <stop offset="100%" stopColor="#FF6B9E" stopOpacity="0" />
          </radialGradient>
        </defs>

        {/* Soft Ambient Halo */}
        <ellipse
          cx="80"
          cy="158"
          rx="42"
          ry="8"
          fill="rgba(232, 93, 148, 0.16)"
        />

        {/* Back Twin-Tails & Hair Volume */}
        <g transform={`translate(${headTx * 0.5}, ${headTy * 0.5})`}>
          <path
            d="M36 58 C18 76, 16 118, 28 140 C35 128, 41 112, 44 92 Z"
            fill="url(#ambraHairBack)"
            stroke="#592D1D"
            strokeWidth="2"
            strokeLinejoin="round"
          />
          <path
            d="M124 58 C142 76, 144 118, 132 140 C125 128, 119 112, 116 92 Z"
            fill="url(#ambraHairBack)"
            stroke="#592D1D"
            strokeWidth="2"
            strokeLinejoin="round"
          />
          <ellipse
            cx="80"
            cy="68"
            rx="46"
            ry="44"
            fill="url(#ambraHairBack)"
            stroke="#592D1D"
            strokeWidth="2"
          />
        </g>

        {/* Sailor Cardigan & Sakura Ribbon Outfit */}
        <g>
          <path
            d="M46 122 C48 112, 62 108, 80 108 C98 108, 112 112, 114 122 L120 162 C96 167, 64 167, 40 162 Z"
            fill="url(#ambraCardigan)"
            stroke="#592D1D"
            strokeWidth="2"
            strokeLinejoin="round"
          />
          {/* Sailor Collar */}
          <path
            d="M58 112 L80 132 L102 112 L94 110 L80 122 L66 110 Z"
            fill="#46334D"
            stroke="#592D1D"
            strokeWidth="1.6"
          />
          {/* Sakura Bow + Amber Brooch */}
          <path
            d="M80 131 L70 125 L72 138 Z M80 131 L90 125 L88 138 Z"
            fill="#FF6B9D"
            stroke="#592D1D"
            strokeWidth="1.4"
          />
          <circle
            cx="80"
            cy="131"
            r="4.2"
            fill="#FFB347"
            stroke="#592D1D"
            strokeWidth="1.4"
          />
        </g>

        {/* Parallax Head + Face */}
        <g transform={`translate(${headTx}, ${headTy})`}>
          {/* Neck */}
          <rect
            x="73"
            y="102"
            width="14"
            height="13"
            rx="5"
            fill="#FFE6D8"
            stroke="#592D1D"
            strokeWidth="1.6"
          />

          {/* Face Contour */}
          <path
            d="M44 64 C44 40, 116 40, 116 64 C116 90, 99 107, 80 108 C61 107, 44 90, 44 64 Z"
            fill="#FFF0E6"
            stroke="#592D1D"
            strokeWidth="2"
          />

          {/* Cheek Blush */}
          <ellipse
            cx="56"
            cy="84"
            rx={showBlush ? 10 : 7}
            ry={showBlush ? 6 : 4.5}
            fill="url(#ambraBlush)"
          />
          <ellipse
            cx="104"
            cy="84"
            rx={showBlush ? 10 : 7}
            ry={showBlush ? 6 : 4.5}
            fill="url(#ambraBlush)"
          />
          {isShy && (
            <g stroke="#FF6B9D" strokeWidth="1.3" strokeLinecap="round">
              <line x1="52" y1="83" x2="55" y2="86" />
              <line x1="57" y1="83" x2="60" y2="86" />
              <line x1="100" y1="83" x2="103" y2="86" />
              <line x1="105" y1="83" x2="108" y2="86" />
            </g>
          )}

          {/* Eyes */}
          {blinking || isClosedHappy ? (
            <g
              fill="none"
              stroke="#4B2838"
              strokeWidth="2.4"
              strokeLinecap="round"
            >
              <path
                d={
                  isClosedHappy
                    ? "M53 75 Q61 67 69 75"
                    : "M53 75 Q61 78 69 75"
                }
              />
              <path
                d={
                  isClosedHappy
                    ? "M91 75 Q99 67 107 75"
                    : "M91 75 Q99 78 107 75"
                }
              />
            </g>
          ) : isShy ? (
            <g
              fill="none"
              stroke="#4B2838"
              strokeWidth="2.3"
              strokeLinecap="round"
              strokeLinejoin="round"
            >
              <path d="M54 70 L66 75 L54 80" />
              <path d="M106 70 L94 75 L106 80" />
            </g>
          ) : (
            <g>
              {/* Left Eye */}
              <ellipse cx="61" cy="75" rx="8.5" ry={isSleepy ? 5.5 : 9.2} fill="#FFFFFF" />
              <g transform={`translate(${pupilDx}, ${pupilDy})`}>
                <ellipse
                  cx="61"
                  cy="76"
                  rx="6.2"
                  ry={isSleepy ? 4.2 : 7.2}
                  fill="url(#ambraIrisGrad)"
                />
                <circle cx="61" cy="76.5" r="2.8" fill="#37162A" />
                <circle cx="58.5" cy="73" r="2.2" fill="#FFFFFF" />
                <circle cx="63.5" cy="78.8" r="1.1" fill="#FFF7D6" />
              </g>
              <path
                d="M51.5 71 Q61 64 70.5 71"
                fill="none"
                stroke="#462234"
                strokeWidth="2.6"
                strokeLinecap="round"
              />

              {/* Right Eye */}
              <ellipse cx="99" cy="75" rx="8.5" ry={isSleepy ? 5.5 : 9.2} fill="#FFFFFF" />
              <g transform={`translate(${pupilDx}, ${pupilDy})`}>
                <ellipse
                  cx="99"
                  cy="76"
                  rx="6.2"
                  ry={isSleepy ? 4.2 : 7.2}
                  fill="url(#ambraIrisGrad)"
                />
                <circle cx="99" cy="76.5" r="2.8" fill="#37162A" />
                <circle cx="96.5" cy="73" r="2.2" fill="#FFFFFF" />
                <circle cx="101.5" cy="78.8" r="1.1" fill="#FFF7D6" />
              </g>
              <path
                d="M89.5 71 Q99 64 108.5 71"
                fill="none"
                stroke="#462234"
                strokeWidth="2.6"
                strokeLinecap="round"
              />
            </g>
          )}

          {/* Focus Mode Study Glasses */}
          {emotion === "focus" && (
            <g
              fill="rgba(255, 248, 252, 0.22)"
              stroke="#B85078"
              strokeWidth="1.9"
            >
              <circle cx="61" cy="75" r="11.5" />
              <circle cx="99" cy="75" r="11.5" />
              <path d="M72.5 75 Q80 72 87.5 75" fill="none" />
            </g>
          )}

          {/* Eyebrows */}
          <g
            fill="none"
            stroke="#7A3E1D"
            strokeWidth="1.8"
            strokeLinecap="round"
          >
            {emotion === "working" || emotion === "focus" ? (
              <>
                <path d="M53 61 L68 63" />
                <path d="M107 61 L92 63" />
              </>
            ) : emotion === "thinking" ? (
              <>
                <path d="M53 60 Q61 57 68 61" />
                <path d="M92 63 Q99 61 107 63" />
              </>
            ) : (
              <>
                <path d="M53 62 Q61 59 68 62" />
                <path d="M92 62 Q99 59 107 62" />
              </>
            )}
          </g>

          {/* Mouth */}
          {emotion === "happy" ? (
            <path
              d="M74 91 Q80 99 86 91 Z"
              fill="#FF7B9C"
              stroke="#592D1D"
              strokeWidth="1.6"
            />
          ) : emotion === "shy" ? (
            <path
              d="M75 93 Q77.5 91 80 93 Q82.5 95 85 93"
              fill="none"
              stroke="#592D1D"
              strokeWidth="1.8"
              strokeLinecap="round"
            />
          ) : emotion === "thinking" ? (
            <circle
              cx="80"
              cy="93"
              r="2.6"
              fill="#FF8CA8"
              stroke="#592D1D"
              strokeWidth="1.5"
            />
          ) : (
            <path
              d="M75 91.5 Q80 95.5 85 91.5"
              fill="none"
              stroke="#592D1D"
              strokeWidth="1.8"
              strokeLinecap="round"
            />
          )}

          {/* Front Bangs & Side Locks + Specular Hair Angel Ring */}
          <path
            d="M39 66 C39 32, 121 32, 121 66 C116 52, 108 49, 102 64 C96 50, 89 48, 83 65 C77 49, 69 49, 62 65 C55 51, 46 52, 39 66 Z"
            fill="url(#ambraHairGrad)"
            stroke="#592D1D"
            strokeWidth="2"
            strokeLinejoin="round"
          />
          {/* Hair Angel-Ring Highlight */}
          <path
            d="M56 45 Q80 39 104 45"
            fill="none"
            stroke="rgba(255, 255, 255, 0.72)"
            strokeWidth="2.8"
            strokeLinecap="round"
          />

          {/* Ahoge (Expressive Top Hair Sprout) */}
          <path
            d="M79 34 C76 20, 92 16, 95 25 C89 24, 84 27, 82 34"
            fill="#FFE0A3"
            stroke="#592D1D"
            strokeWidth="1.8"
            strokeLinejoin="round"
          />

          {/* Sakura-Amber Hairclip */}
          <g transform="translate(103, 52) rotate(14)">
            <rect
              x="-8"
              y="-4"
              width="16"
              height="8"
              rx="4"
              fill="#FF6B9D"
              stroke="#592D1D"
              strokeWidth="1.5"
            />
            <circle cx="0" cy="0" r="2.6" fill="#FFD166" />
          </g>

          {/* Status Emote Badge */}
          {emotion === "thinking" && (
            <text
              x="123"
              y="44"
              fontSize="16"
              fontWeight="700"
              fill="#E85D94"
            >
              ?
            </text>
          )}
          {emotion === "sleepy" && (
            <text
              x="120"
              y="42"
              fontSize="13"
              fontWeight="700"
              fill="#5EC8F8"
            >
              Zzz
            </text>
          )}
        </g>

        {/* Interactive Hit Zones: Head-Pat (top) & Cheek-Poke (middle) */}
        <rect
          x="36"
          y="16"
          width="88"
          height="46"
          fill="transparent"
          style={{ cursor: "grab" }}
          data-testid="pet-hit-head"
          onClick={() => {
            spawnParticle("🌸", 30 + Math.random() * 40, 16);
            onPatHead?.();
          }}
        />
        <rect
          x="38"
          y="62"
          width="84"
          height="96"
          fill="transparent"
          style={{ cursor: "pointer" }}
          data-testid="pet-hit-body"
          onClick={() => {
            spawnParticle("♥", 32 + Math.random() * 38, 34);
            onPokeCheek?.();
          }}
        />
      </svg>
    </div>
  );
};
