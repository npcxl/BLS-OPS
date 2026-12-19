import { createContext } from "react";
import type { DatabaseConversation } from "./database-conversation";

export const DatabaseContext = createContext<{ task?: DatabaseConversation; revision: number }>({ revision: 0 });
