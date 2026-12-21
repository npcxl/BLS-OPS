export interface GitGrant {
  id: string;
  serverId: string;
  repository: string;
  username: string;
  sshKeyPath?: string;
  allowPush: boolean;
  endpoint: [host: string, port: number, login: string, fingerprint: string];
  valid: boolean;
}

// Write only. Never put the draft into the domain store or conversation history.
export interface GitGrantDraft extends Pick<GitGrant, "serverId" | "repository" | "username" | "allowPush"> {
  id?: string;
  token?: string;
  sshKeyPath?: string;
}

export interface GitGrantSuggestion {
  serverId: string;
  repository: string;
  sshKeyPath: string;
  ssh: boolean;
}
