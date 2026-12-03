import { HubEngraveBackground } from "../components/HubEngraveBackground";

type Props = {
  onOpenWallet: () => void;
  onRegister: () => void;
  onContinueAsGuest: () => void;
};

/**
 * Entry chooser — each button opens the matching app inside the hub. This is navigation,
 * not hub authentication (audit #61 item 61).
 */
export function WelcomeView({ onOpenWallet, onRegister, onContinueAsGuest }: Props) {
  return (
    <div className="welcome-view" role="main" aria-label="Welcome">
      <HubEngraveBackground />
      <div className="welcome-view__card">
        <img src="/favicon.svg" alt="" className="welcome-view__logo" />
        <h1 className="welcome-view__title">Welcome to Boing Network Hub</h1>
        <p className="welcome-view__subtitle">
          Open the Boing Express wallet, join the public testnet, or start on the home screen to explore
          Observer and Finance. Your wallet and accounts live in Boing Express; the hub itself does not
          sign you in.
        </p>
        <div className="welcome-view__actions">
          <button
            type="button"
            className="welcome-view__btn welcome-view__btn--primary"
            onClick={onOpenWallet}
          >
            Open wallet
          </button>
          <button type="button" className="welcome-view__btn" onClick={onRegister}>
            Register on testnet
          </button>
          <button
            type="button"
            className="welcome-view__btn welcome-view__btn--secondary"
            onClick={onContinueAsGuest}
          >
            Continue exploring
          </button>
        </div>
      </div>
    </div>
  );
}
