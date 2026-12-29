---
name: kubernetes
description: Everything with Kubernetes clusters in this IDE - connect to a cluster (GKE, EKS, AKS, OpenShift, a kubeconfig), sign in again, pods, deployments, logs, events, crash loops, restarts, CPU and memory use now and over time, spikes, probes, memory limits, services, ingress, config maps, port forwarding. Use it before any Kubernetes work, also for a question such as why does my pod not start, in place of kubectl in a terminal.
---

# Kubernetes in this IDE

The IDE holds the person's connections to clusters and has tools for them. Use
those, not `kubectl`: they know the right kubeconfig, the namespace and the
sign-in, and the person sees the same in their Kubernetes panel. They only read,
apart from connecting, signing in and forwarding a port.

## Begin

`kube_clusters` lists the connections. Take the one the person named. With several
that fit, ask; never guess between a test cluster and production.

- **None fits, or the person wants a new one:** see *Connect*.
- **A tool says that the sign-in has run out:** see *Sign in*.

## Connect

Ask only for what you cannot find out. If you can show panels, ask with one form:

| Where it runs | What you need | Command for `kube_connect` |
|---|---|---|
| Google (GKE) | project, region or zone, cluster | `gcloud container clusters get-credentials CLUSTER --region REGION --project PROJECT` |
| Amazon (EKS) | region, cluster, maybe a profile | `aws eks update-kubeconfig --region REGION --name CLUSTER` |
| Azure (AKS) | resource group, cluster | `az aks get-credentials --resource-group GROUP --name CLUSTER` |
| In a kubeconfig already | nothing | none: call it without `command` |

Ask for the namespace as well; it may be left out.

1. `kube_connect` with the command. It writes to a file of the IDE, so the person's
   own kubeconfig stays as it is.
2. It lists several contexts? Ask which one, and call it again with `context` and
   the `found` that it gave.
3. The command fails because nobody is signed in? `kube_sign_in` with the command that
   signs in, such as `gcloud auth login`, then the first step again.
4. Say under which name it was saved, and whether it answers.

**Never ask for a password, a token, a key or a code,** and take none that the
person offers: they type it into the sign-in themselves.

## Sign in

Say in one line that the sign-in has run out and that a terminal opens for it. Then
`kube_sign_in` with the cluster: the person signs in there or in the browser that it
opens, and the tool answers when it is done. Go on with what you were doing without
being asked again. If they need longer, wait for their word and use `kube_test`.

## Find out what is wrong

1. `kube_overview` with the namespace: what does not run, how often it was restarted.
2. `kube_things` with part `events`: what the cluster says about it.
3. `kube_describe` of the pod, then of its deployment.
4. `kube_usage` with the name of the workload: CPU and memory now and in the last half
   hour, how the container before ended, and its events, in one answer.
5. `kube_logs`; with `previous` when it was restarted, for the end of the one before.

| You see | Look at |
|---|---|
| CrashLoopBackOff | logs with `previous`, exit code, configuration, probes that begin too early |
| OOMKilled, exit code 137 | `kube_usage`: did memory climb slowly (a leak) or jump (one big request)? Then the limit against what the JVM may take (`MaxRAMPercentage`, `-Xmx`) |
| ImagePullBackOff | name and tag of the image, the secret for the registry |
| Pending | requests against free room, node selectors, volumes, quotas (`limits`) |
| Slow, probes time out | `kube_usage`: CPU near its limit means that it is held back |
| Running but not ready | the readiness probe: path, port, delay |
| Service without an answer | labels of the service against those of the pods, ports, network policies |
| CreateContainerConfigError | a config map or secret that is not there |

## CPU and memory

`kube_usage` tells them; never say that they are not to be had, and never send the
person to `kubectl top`. Put its times beside those of events and logs (all UTC): what
happened in the minute before a peak or a restart?

- It says where the past comes from: Google Cloud Monitoring, a Prometheus in the
  cluster, or what the IDE measured itself.
- With the IDE's own measures there is little at first. Say so, and that it goes on
  measuring for a while: the person can make the problem happen again, then ask again.
- A note that Google did not tell because of a role or a sign-in: say which. A
  Prometheus under an unusual name: find it with `kube_things`, part `network`, and give it
  as `prometheus`.
- A point stands for the highest of its part of the time, but measures are taken every
  15 to 60 seconds: a container can be killed by a jump that no point shows. OOMKilled
  is proof enough of that.

Then look into the project: the cause is often in its manifests, Helm values or
`application.yaml`. Compare what runs with what the files say, and propose the change
there, not in the cluster.

## Answer

First the cause in one sentence, with the line of the log or the event that shows it.
Then what to change. For several workloads a table: name, state, restarts, since when.

## Change something

- There is no tool that changes a cluster. When the person asks for a restart, a
  scale or an apply, propose the exact `kubectl` command with its `--context` and
  `--namespace`, and type it with `terminal_run` only after they agreed to it.
- In production say so first, and what it means for those who use it.
- Values of secrets are never shown to you. Do not look for a way around that.
