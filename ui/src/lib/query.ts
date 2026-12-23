import { QueryClient } from "@tanstack/react-query";

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: 1,
      refetchOnWindowFocus: false,
      staleTime: 30_000,
    },
    mutations: {
      retry: 0,
    },
  },
});

export const queryKeys = {
  appInfo: ["app-info"] as const,
  settings: ["settings"] as const,
  connections: ["connections"] as const,
  routePolicy: ["route-policy"] as const,
  snapshot: ["snapshot"] as const,
};
