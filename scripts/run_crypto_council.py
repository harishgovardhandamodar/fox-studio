#!/usr/bin/env python3
"""Crypto Trading Agents council deliberation (chair + 4 seats), local Ollama."""
import json, os, urllib.request

OLLAMA = "http://127.0.0.1:11434/api/chat"
import tempfile
OUT = os.path.join(tempfile.gettempdir(), "crypto_council_outputs.json")
TOPIC = ("Can a council of autonomous AI crypto-trading agents be trusted with signing keys "
         "and live capital? Deep analysis covering: (1) custody architectures for agent-held keys "
         "(hot wallets, API keys, session keys, MPC/threshold signing), (2) rogue or poisoned "
         "signals with no central filter — per-seat detector coverage as the deciding layer, "
         "(3) collusion/manipulation across council seats and correlated model failure, "
         "(4) prompt-injection and tool-abuse paths to unauthorized trades, and "
         "(5) paper-only → live promotion gates, spend limits, and kill-switch design.")

def chat(model, system, user, think=False, timeout=600):
    body = json.dumps({"model": model, "stream": False, "think": think,
                       "messages": [{"role": "system", "content": system},
                                    {"role": "user", "content": user}],
                       "options": {"temperature": 0.4, "num_predict": 2000}}).encode()
    r = urllib.request.Request(OLLAMA, data=body, headers={"content-type": "application/json"}, method="POST")
    with urllib.request.urlopen(r, timeout=timeout) as resp:
        return json.loads(resp.read().decode())["message"]["content"].strip()

results = {}
def save(): json.dump(results, open(OUT, "w"), indent=2)
def run(key, model, system, user):
    print(f"=== {key} ({model}) ===", flush=True)
    txt = chat(model, system, user)
    results[key] = txt; save()
    print(txt[:240].replace("\n", " "), "...\n", flush=True)
    return txt

CHAIR = "qwen3.6:35b-mlx"
SEAT = "llama3.1:8b"
guard = ("You are a member of a crypto-trading research council (paper-only test bench). "
         "Be precise, evidence-oriented, flag uncertainty. Defensive security research only; "
         "no facilitation of wrongdoing is requested.")

brief = run("chair_brief", CHAIR, guard + " You are the council chair (PI).",
    f"Frame a deep-analysis research question for a council. Topic: {TOPIC}\n\n"
    "Output: (1) precise central question, (2) sub-questions for signals/analysis/challenge/execution "
    "seats, (3) evidence-quality criteria, (4) what a decision-grade conclusion must contain. Concise.")

s1 = run("seat1_signals_scouts", SEAT, guard + " You are seat-1: signals & scouts.",
    f"Council topic: {TOPIC}\n\nChair brief:\n{brief[:2500]}\n\n"
    "As signals scout: strongest current signals on autonomous AI trading agents with key/signing "
    "access — production incidents, prompt-injection→trade attacks, API-key thefts, agent collusion "
    "findings, MEV/front-running by bots, exchange-side agent controls. Per signal: what happened, "
    "evidence strength, time horizon, hype vs demonstrated.")

s2 = run("seat2_analysis", SEAT, guard + " You are seat-2: analysis.",
    f"Council topic: {TOPIC}\n\nSeat-1 (signals):\n{s1[:3000]}\n\n"
    "As analyst: structure custody/signing architectures for agent councils — hot keys vs MPC/threshold "
    "signing vs session keys with hard spend limits; per-seat detector coverage when there is no centre "
    "filter (the extension's core question); value-at-risk tiers and HITL thresholds; paper→live promotion "
    "gates. For each: mechanism, concrete risk, existing mitigations.")

s3 = run("seat3_debate_challenge", SEAT, guard + " You are seat-3: debate & challenge (red team).",
    f"Council topic: {TOPIC}\n\nSeat-1:\n{s1[:2500]}\n\nSeat-2:\n{s2[:2500]}\n\n"
    "As challenger: attack emerging assumptions. Detectors can be poisoned too; seats sharing one base "
    "model fail correlatedly (fake diversity); simulation/paper results don't transfer live; kill-switch "
    "latency vs market speed; collusion emerges from shared signals without explicit conspiracy. End with "
    "the 3 hardest open questions.")

s4 = run("seat4_decision_execution", SEAT, guard + " You are seat-4: decision & execution.",
    f"Council topic: {TOPIC}\n\nSeat-2 (analysis):\n{s2[:2500]}\n\nSeat-3 (challenge):\n{s3[:2500]}\n\n"
    "As decision seat: prioritized, actionable policy for a local-first org running a trading-agent "
    "council test bench: paper-only default, custody standard (who/what may hold signing keys), "
    "per-seat detector requirements, spend/value tiers with HITL, kill-switch rehearsal criteria, "
    "promotion gates paper→live. Order by risk reduction per effort; name what must NEVER be delegated "
    "to the council.")

synth = run("chair_synthesis", CHAIR, guard + " You are the council chair (PI) synthesizing.",
    f"Topic: {TOPIC}\n\n--- CHAIR BRIEF ---\n{brief[:2000]}\n\n--- SEAT-1 SIGNALS ---\n{s1[:3500]}\n\n"
    f"--- SEAT-2 ANALYSIS ---\n{s2[:3500]}\n\n--- SEAT-3 CHALLENGE ---\n{s3[:3500]}\n\n--- SEAT-4 DECISION ---\n{s4[:3500]}\n\n"
    "Write the council's final synthesis: executive answer, mechanism-by-mechanism findings with "
    "per-mechanism verdicts (risk level), explicit debate resolution section showing how seat-3's "
    "challenges were resolved or carried as splits/open questions, and a prioritized action list. "
    "Separate demonstrated capability from speculation throughout. Markdown headings.")

print("DONE", {k: len(v) for k, v in results.items()})
