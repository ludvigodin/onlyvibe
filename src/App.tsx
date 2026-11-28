import { useEffect } from "react";
import { HUD } from "./components/game/HUD";
import { World } from "./components/game/World";
import { StartScreen } from "./screens/StartScreen";
import { useGameStore } from "./stores/gameStore";
import "./App.css";

function App() {
  const screen = useGameStore((s) => s.screen);
  const bootstrap = useGameStore((s) => s.bootstrap);

  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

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
