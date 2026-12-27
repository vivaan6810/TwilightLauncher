import type { WeatherKind } from "./Weather";

const paint = { snow: "#e5a735", rain: "#5197aa", leaves: "#cc6839", petals: "#b97886" };
const attachments = {
  snow: <path fill="#b4c7d3" stroke="#edf6fb" d="M25 9Q25 16 32 18V19H28Q22 16 23 9Z" />,
  rain: <><path stroke="#badce4" strokeWidth="3" d="M23 16H31"/><path stroke="#477786" strokeWidth="2" d="M22 19H32"/></>,
  leaves: <path fill="none" stroke="#cbb08a" strokeWidth="1.4" d="M23 12H28L31 19M26 12L28 19M24 12L25 19M22 12L22 19"/>,
  petals: <><circle cx="27" cy="15" r="4.2" fill="#84565c" stroke="#efb8a4" strokeDasharray="2 1"/><circle cx="27" cy="15" r="2" fill="#d8b798"/></>,
};

export function SweeperBot({ kind }: { kind: WeatherKind }) {
  return <svg width="40" height="25" viewBox="0 0 32 20" focusable="false" aria-hidden="true" color={paint[kind]}>
    <g className="chassis">
      <path fill="#25323b" d="M1 8H20L23 13V16H1Z"/>
      <path fill="currentColor" d="M1 6H11V10H21L22 13H1Z"/>
      <path stroke="#653d2c" d="M3 8H8M3 10H8"/>
      <path stroke="#ffeeac" strokeWidth="2" d="M19 12H22"/>
    </g>
    {[6, 17].map(x => <g key={x} className={x === 6 ? "wheel back" : "wheel front"}>
      <circle cx={x} cy="16" r="4" fill="#15222c"/>
      <circle cx={x} cy="16" r="2.5" fill="#72818c"/>
      <circle cx={x} cy="16" r="1" fill="#d5dfe3"/>
    </g>)}
    <g className="cab">
      <path fill="currentColor" d="M9 11V1H20L23 11Z"/>
      <path fill="#1b303d" d="M11 3H19L21 9H11Z"/>
      <path stroke="#b0e4fb" d="M12 4H18"/>
      <path stroke="#fffbe0" strokeWidth="1.6" d="M16 5V8M19 5V8"/>
      <path stroke="#c4d2d6" d="M8 1H21"/>
    </g>
    <g className="tool">
      <g className="arm" style={{ transformOrigin: "17px 14px", transform: "rotate(calc(var(--raised, 0) * -52deg))" }}>
        <path stroke="#a4afb7" strokeWidth="2" d="M17 14H27"/>
        <circle cx="17" cy="14" r="1" fill="#43505b"/>
        <g className="head" style={{ transformOrigin: "27px 14px", transform: "rotate(calc(var(--raised, 0) * 42deg))" }}>
          {attachments[kind]}
        </g>
      </g>
    </g>
  </svg>;
}
