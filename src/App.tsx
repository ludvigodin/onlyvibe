import { useEffect, useState } from "react";
import { HUD } from "./components/game/HUD";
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
          <h1>Walkvibe</h1>
          <p className="lede">
            Open the Walkvibe app window from <code>npm run tauri dev</code>.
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
          <p className="eyebrow">Local-first · Offline-ready</p>
          <h1>Walkvibe</h1>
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
      <World />
      <HUD />
    </div>
  );
}

export default App;
