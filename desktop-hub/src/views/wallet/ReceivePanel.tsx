import { useMemo } from "react";
import qrcode from "qrcode-generator";
import { CopyButton } from "../observer/common";

function qrPath(text: string): { d: string; size: number } {
  const qr = qrcode(0, "M");
  qr.addData(text);
  qr.make();
  const n = qr.getModuleCount();
  let d = "";
  for (let r = 0; r < n; r++) for (let c = 0; c < n; c++) if (qr.isDark(r, c)) d += `M${c} ${r}h1v1h-1z`;
  return { d, size: n };
}

export function ReceivePanel({ address }: { address: string }): React.ReactElement {
  const { d, size } = useMemo(() => qrPath(address), [address]);
  return (
    <div className="wallet__receive">
      <svg
        className="wallet__qr"
        viewBox={`-2 -2 ${size + 4} ${size + 4}`}
        role="img"
        aria-label={`QR code for ${address}`}
        shapeRendering="crispEdges"
      >
        <rect x={-2} y={-2} width={size + 4} height={size + 4} fill="#fff" />
        <path d={d} fill="#000" />
      </svg>
      <div>
        <h2 className="wallet__h2">Your address</h2>
        <p className="wallet__mono wallet__break">{address}</p>
        <CopyButton value={address} label="Copy address" />
        <p className="wallet__muted wallet__small">
          Send only BOING and Boing tokens to this address. It is the same on testnet and mainnet.
        </p>
      </div>
    </div>
  );
}
