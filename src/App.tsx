import { useEffect, useState } from "react";
import { HUD } from "./components/game/HUD";
import { MutatingProgressPoller } from "./components/game/MutatingProgressPoller";
import { World } from "./components/game/World";
import { StartScreen } from "./screens/StartScreen";
import { runningInTauri } from "./services/tauri";
import { useGameStore } from "./stores/gameStore";
import "./App.css";

function App() {
  const screen = useGameStore((s) => s.screen);
  const bootstrap = useGameStore((s) => s.bootstrap);
  const [inTauri, setInTauri] = useState(true);

  useEffect(() => {
    const ok = runningInTauri();
    setInTauri(ok);
    if (ok) {
      void bootstrap();
    }
  }, [bootstrap]);

  if (!inTauri) {
    return (
      <div className="start-screen">
        <div className="start-atmosphere" aria-hidden />
        <main className="start-panel">
          <p className="eyebrow">Desktop app required</p>
          <h1>OnlyVibe</h1>
          <p className="lede">
            Open the OnlyVibe app window from <code>npm run tauri dev</code>.
            The browser preview at localhost cannot call Tauri APIs.
          </p>
        </main>
      </div>
    );
  }

  if (screen === "loading") {
    return (
      <div className="start-screen">
        <div className="start-atmosphere" aria-hidden />
        <main className="start-panel">
          <p className="eyebrow">Local-first</p>
          <h1>OnlyVibe</h1>
          <p className="lede">Opening your last walk…</p>
        </main>
      </div>
    );
  }

  if (screen === "start") {
    return <StartScreen />;
  }

  return (
    <div className="game-shell">
      <MutatingProgressPoller />
      <World />
      <HUD />
    </div>
  );
}

export default App;
