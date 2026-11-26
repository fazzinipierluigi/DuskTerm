# Report del mattino — 2026-11-26

Piano "SSH gaps and Phase 7" (`docs/superpowers/plans/2026-11-25-ssh-gaps-and-phase7.md`) completato: tutti i 13 task (più il 9b) sono chiusi e hanno superato la revisione finale dell'intero branch. Tutto è su `develop`, a `09c64d8` più i commit di documentazione di stamattina. Niente push, niente merge su `main`.

## Il kit per i benchmark Windows

Ci sono due zip in `dist/`, uguali tranne per il modo in cui è compilato `duskterm.exe`:

| Zip | Build | Dimensione |
|---|---|---|
| `dist/duskterm-bench-kit-windows.zip` | `x86_64-pc-windows-gnu` (mingw, in Docker) | 17,833,584 B |
| `dist/duskterm-bench-kit-windows-xwin.zip` | `x86_64-pc-windows-msvc` con cargo-xwin (licenza Microsoft accettata col tuo OK) | 17,453,440 B |

Entrambi sono compilati dallo stesso commit `09c64d8`, con gli script PowerShell corretti.

Come si usa (dettagli in `bench/windows/README.md`, che è anche dentro lo zip):

1. Estrai lo zip, per esempio in `C:\duskterm-bench`.
2. Chiudi i programmi pesanti e collega il portatile alla corrente.
3. In PowerShell, in quella cartella:

```powershell
powershell -ExecutionPolicy Bypass -File .\run.ps1 -Machine office
```

Il giro completo dura 15–40 minuti. Le finestre si aprono e si chiudono da sole: non scriverci dentro. Per un giro corto aggiungi `-Levels Low,Medium`. Alla fine rimandami la cartella `results`. Se il PC aziendale blocca lo script anche con `Bypass`, annota il messaggio di errore: anche quello è un risultato utile.

Sul portatile, `build.ps1` compila anche lì con MSVC, per avere il terzo candidato.

Il kit rimuove dai risultati il nome utente, il nome del PC e il dominio aziendale (`USERDNSDOMAIN`).

## Cosa non ho potuto verificare qui

- Windows PowerShell 5.1 reale: gli script sono passati alle regole di compatibilità 5.1 di PSScriptAnalyzer e a un dry run con `pwsh`, ma non sono mai girati su una 5.1 vera.
- Gli shader DXBC compilati con vkd3d al posto di `fxc` su un driver D3D11 reale. Se la finestra resta nera o DuskTerm non parte, è il primo indiziato: provare l'altro zip aiuta a capirlo.
- Contatori GPU via CIM e `taskkill` sui PC gestiti.

## Cosa è cambiato stanotte

- **Task 11 — finestra a discesa (quake):** il docking di Tabby e la scorciatoia globale toggle-window su X11. Ctrl-Space resta la scorciatoia predefinita come in Tabby, ma è attiva solo se la finestra è agganciata o se l'hai impostata tu (riga "Differs from Tabby" in `docs/AUTONOMOUS-DECISIONS.md`).
- **Task 12 — giro di ottimizzazione:** trovata la causa dei test intermittenti di settings: il file watcher reagiva anche alle letture (`ACCESS_OPEN`) e ricaricava la configurazione all'infinito. Memoria anonima a riposo 8.6–8.7 MiB (budget 35), binario 48.4 MB (budget 60). Dettagli in `docs/benchmarks/optimization-2026-11-25.md`.
- **Task 13 — kit Windows:** quello descritto sopra, più la telemetria solo per i benchmark (feature `bench-telemetry`, non è nel prodotto) e l'agente SSH sulla named pipe di Windows.
- **Revisione finale (opus), con un giro di correzioni,** che ha trovato e corretto:
  - il login Auto chiedeva la password a ogni connessione quando c'era un agente SSH con chiavi rifiutate, ignorando la password salvata (succedeva con i profili importati da Tabby);
  - un jump host con sola password falliva se c'era un agente SSH;
  - il timeout di 15 s scattava mentre scrivevi un codice OTP;
  - aprire la palette sopra una domanda MCP o SSH bloccava la coda di domande;
  - spegnere il modulo MCP non chiudeva i client già connessi;
  - i known hosts importati da Tabby perdevano il tipo di chiave, con il rischio di un falso allarme "chiave cambiata". Nella tua configurazione dell'ufficio: 49 host, 48 ECDSA e 1 ssh-dss, nessuno con più tipi;
  - piccole correzioni di sicurezza: cookie X11, socket MCP fuori da `/tmp`, catena di jump;
  - le pagine dei moduli spenti ora sono nascoste nelle impostazioni.

## Da decidere o da fare tu

1. **Misure prima del merge su `main`:** avvio a freddo (≤150 ms), memoria per tab (≤6 MB) e il confronto `cat` con Alacritty su una macchina tranquilla. Ieri sera `cat` era a 1.18× Alacritty (al mattino era 0.91×), ma con il carico intorno a 200, quindi il numero non è affidabile. Stanotte non ho misurato niente: con un carico di 200–250 (dagli agenti YggdrasilPBX dell'altra sessione) i numeri non avrebbero avuto senso.
2. **Avviso "esistono già chiavi di un altro tipo":** quando un server presenta una chiave di un algoritmo nuovo, DuskTerm mostra la normale richiesta di fiducia (Annulla è la scelta predefinita). OpenSSH aggiunge un avviso esplicito. Lo consiglio prima del merge.
3. **Formato di known hosts:** le righe ora possono avere un terzo campo (l'algoritmo). Le righe vecchie si leggono ancora, ma un binario precedente vedrebbe le righe nuove come "CHANGED". Non lo considero un formato irreversibile, ma se preferisci un altro formato è il momento di dirlo.
4. Il test `mcp_ui` è fallito una volta su quattro (2 controlli su 8) con il carico alto; le tre ripetizioni sono passate. Sembra un problema di tempi, ma non è dimostrato.

## Decisioni che ho preso al posto tuo

Tutte sono nel ledger di piano. Ognuna con il costo se è sbagliata:

- Task 11 è partito dal lavoro non committato (WIP) lasciato nell'albero. Costo: anche il WIP è passato in revisione.
- Ctrl-Space toggle-window è attivo solo con il docking o se l'hai impostato tu. Costo: una piccola differenza da Tabby con il docking spento.
- Le stringhe nuove di Tabby sono in `tabby-it-IT.po` come le altre. Costo: nessuno.
- La chiusura del piano è stata spostata dopo Task 13. Costo: nessuno.
- Le toolchain Windows (mingw, pwsh, cargo-xwin) solo dentro Docker, niente installato sul tuo sistema. Costo: build più lente.
- Licenza Microsoft per xwin: non accettata finché è arrivata solo tramite un altro agente, poi accettata col tuo OK diretto.
- Gli zip sono stati ricompilati dopo ogni giro di correzioni, perché contengano gli script giusti. Costo: tempo di build.
- Misure di fine fase rimandate a te, su una macchina tranquilla. Costo: `main` aspetta.
- Il giro finale di correzioni ha incluso anche i minor di sicurezza più economici. Costo: un diff più grande da rivedere.
- La build xwin è stata rifatta dopo le correzioni, perché la prima leggeva l'albero mentre veniva modificato. Costo: una compilazione in più.
- known hosts con il terzo campo algoritmo, considerato additivo. Costo: un'eventuale migrazione se vuoi un altro formato.
- L'avviso "chiavi di altro tipo" e l'aggiornamento delle righe importate senza tipo sono rimandati a te. Costo: fino ad allora, una richiesta di fiducia normale e un possibile falso CHANGED, solo su archivi importati prima di stanotte su `develop`.
