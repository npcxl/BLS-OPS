import { createRoot } from "react-dom/client";
import { DesktopNotificationWindow } from "./window";
import "@/styles/globals.css";

// Independent of the workbench, its conversation history and its startup effects.
document.addEventListener("contextmenu", event => event.preventDefault());
createRoot(document.getElementById("root")!).render(<DesktopNotificationWindow />);
