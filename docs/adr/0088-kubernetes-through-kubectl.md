# ADR-0088: Kubernetes is read through the person's own `kubectl`

Status: accepted (2026-12-26)

## Context

Backend developers look at what runs in a cluster all day: which pods fail, why,
what the log says, how to reach a port. Companies hand out access as a
kubeconfig, often by a command of the cloud (`aws eks update-kubeconfig`,
`gcloud container clusters get-credentials`, `az aks get-credentials`), one per
environment, and signing in runs further programs. A client library would have
to repeat all of that: exec plugins, proxies, company certificates, OpenShift.

## Decision

1. **`kubectl` is the client.** The daemon finds it in `PATH`, in the usual
   places or at the setting `kube.kubectl`, and runs it as a supervised child
   with a memory cap. No library is added. When it is missing, the window says
   how to get it; nothing is downloaded.
2. **`kubectl proxy` is not used.** A port on this computer that speaks with the
   person's rights would be open to every other program on it.
3. **The window only reads.** It has no command that changes a cluster. For
   everything else it opens a terminal whose `KUBECONFIG` means this cluster and
   this namespace; the person's own file is not switched for that.
4. **A connection is a context under a name**, with a first namespace, a colour
   and the mark *production*. The person's own kubeconfig is referred to where it
   lies, because their other tools renew it there. From a file, a pasted text or
   a command, a copy with only the chosen context is kept (`kubectl config view
   --flatten --minify`).
5. **Kept files lie in the data folder `clusters`**, files `0600`, folder `0700`,
   as `kubectl` itself keeps them. The keychain does not serve: `kubectl` needs a
   file, and Windows keeps no more than 2,560 bytes under a name.
6. **A command runs in the person's own shell with `KUBECONFIG` set to a new
   file**, so what they have is not changed. What it writes there, or prints, is
   taken. The command is kept to fetch the file again, unless it holds a secret.
7. **A kubeconfig can start programs.** Which one is shown before it is kept or
   tested; a file that was only looked at runs nothing.
8. **One watch while somebody looks.** A full list first; `get pods
   --watch-only` then says what changed, with a new list at most every 3 seconds
   and at least every minute. Half a minute after the window was last seen, all
   of it ends. Parts one may not see are named; the rest is shown.
9. **Secrets by name only.** Values stay in the cluster until one is asked for;
   it is not written anywhere. Environment values of pods are never sent to the
   window: the debugger's port is found in the daemon.
10. **Ports are forwarded to `127.0.0.1` only**, to the same number when it is
    free, and connected again by themselves. The debugger attaches through one,
    and asks first in production.

## Consequences

- What `kubectl` can sign in to works here, and what it cannot does not.
- Each question starts a process (some 40 MB for a second or so); while a window
  is open one stays for the watch, one for each open log and each port.
- An IDE started from the desktop may have a shorter `PATH` than the shell. The
  person's shell is asked for commands; `kubectl` is also looked for in the usual
  places.
- Scaling, restarting, editing and Helm are for the terminal.
