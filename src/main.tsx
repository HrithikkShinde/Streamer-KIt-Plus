import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import ChatOverlayWindow from "./components/ChatOverlayWindow";
import VolumeMixerWindow from "./components/VolumeMixerWindow";
import "./index.css";

const params = new URLSearchParams(window.location.search);
const view = params.get("view");

if (view === "chat-overlay") {
  document.documentElement.classList.add("chat-overlay-doc");
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {view === "chat-overlay" ? (
      <ChatOverlayWindow />
    ) : view === "volume-mixer" ? (
      <VolumeMixerWindow />
    ) : (
      <App />
    )}
  </React.StrictMode>
);
