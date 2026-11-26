# Rapporto della sera, 2026-11-25

Lavoro del piano `docs/superpowers/plans/2026-11-25-ssh-gaps-and-phase7.md` (lacune SSH e resto
della Fase 7), fatto in autonomia. Tutto è su `develop` in locale: nessun push, niente pubblicato.
Resta aperto il Task 13 (kit di benchmark per Windows).

## Fatto

| Area | Cosa funziona | Commit |
|---|---|---|
| SSH: agente | Login con l'agente SSH, come il metodo Agent e Auto di Tabby | `5f7e29b` |
| SSH: inoltro dell'agente | `agentForward` di Tabby, importato, interruttore nella pagina Avanzate | `7e648be` |
| SSH: jump host | `jumpHost` di Tabby, catene ammesse, cicli rifiutati | `3a4bdfc` |
| SSH: inoltro X11 | `x11` di Tabby, con cookie finto come OpenSSH | `135d77e` |
| SSH: keyboard-interactive | Ogni domanda del server nella palette, una alla volta; metodo Interactive di Tabby | `48c7e64` |
| Profilazione | `hotpath` dietro le feature `hotpath` e `hotpath-alloc`, mai nel build normale | `135ac72` |
| Pagine dei moduli | Quick commands, Highlight e Title control hanno la loro pagina nelle impostazioni | `9069253` |
| `mcp-server` | I client MCP usano gli strumenti del modulo AI, con approvazione, via socket locale | `1f83348` |
| `background` | Un'immagine dietro il testo, con opacità, dalla pagina delle impostazioni | `b4f370c` |
| Import da Tabby | Schemi di colori personalizzati e chiavi host fidate (dalla tua config dell'ufficio) | `14bec53` |
| Plugin WASM | Host wasmtime con l'interfaccia versionata `duskterm:plugin` | `d5f99c2` |
| `quake` | Aggancio al bordo e tasto globale "Mostra/nascondi finestra" su X11 | `1377938`, `9acb225` |
| Giro di ottimizzazione | Vedi sotto | `313ec62`, `485bbbe`, `8ed3618` |

## Misure rispetto ai budget

Ambiente: `mutter` headless (2560×1440, 60 Hz, iGPU Intel Arc) per memoria, CPU e `cat`; i flussi
con tasti veri nel container `duskterm-smoke` (Xvfb, llvmpipe). Il tuo desktop non è stato usato.

| Misura | Budget | Ora |
|---|---|---:|
| Memoria anonima a riposo (`Anonymous`) | ≤ 35 MB | 8,64-8,71 MiB |
| Pagine di codice accanto (`Private_Clean`) | da riportare | 5,16-5,19 MiB |
| CPU a riposo | ~0% | 0% |
| `cat` 500 MB | ≤ 1,5× Alacritty | 1,18× (6,84 s contro 5,79 s) |
| Lavoro dell'app per tasto, p95 | ≤ 8 ms | 0,88 ms |
| Binario release | ≤ 60 MB | 48,4 MB (48.413.472 byte) |
| `cargo deny check` | ok | ok (solo avvisi di versioni duplicate) |
| Flussi con tasti veri | tutti | 24 flussi: 21 passano sul binario `b763454`; i 3 che fallivano (`i18n_ui`, `phase2_ui`, `profiles_ui`) passano col binario corretto, rieseguiti solo loro e `settings_ui` (4 flussi) |

Non misurati stasera: avvio a freddo e memoria per tab. Un altro progetto ha tenuto la macchina
a carico 200-260, con swap, per quasi tutta la sera: i tempi di avvio non sarebbero stati
attendibili. Docker ha lasciato container in "Created" per molti minuti; quei giri sono stati
ripetuti.

## Il collo di bottiglia trovato: il ricaricamento della config non si fermava mai

`notify` segnala anche l'apertura di un file. Il ricaricamento a caldo della config rileggeva il
file a ogni evento, e quella lettura era un nuovo evento: bastava una lettura dall'esterno (un
`grep`, un backup, un editor, la pagina "File di configurazione") per avviare un ricaricamento
ogni ~120 ms senza fine. Sul terminale costava poco ma non zero (letture continue e un po' di
CPU); con le impostazioni aperte voleva dire ridisegnare la pagina 8-10 volte al secondo. Su
llvmpipe, con questo ciclo attivo, un tasto premuto subito dopo un altro aspettava 0,4-1,1 s, e
di più a macchina carica: i controlli dei test con attese fisse leggevano troppo presto. È questa
la causa dei fallimenti "a caso sotto carico" di `settings_ui.sh`. Lo stesso difetto c'era nella modifica dei file via SFTP.

Corretto in `313ec62`: i watcher ascoltano solo scritture, creazioni, rimozioni e rinomine. Con le
impostazioni aperte dopo una lettura del file: da 40-49 a 9-10 frame ogni 5 s (resta il
lampeggio del cursore). In più i flussi aspettano lo stato che controllano invece di dormire un
tempo fisso (`485bbbe`, `8ed3618`): a carico 200+ `settings_ui` passa 26 su 26 invece di 21.

Trovato anche: `phase2_ui.sh` falliva sempre dopo l'aggiunta delle righe Docking nella pagina
Finestra (contava i tasti Giù). Ora cerca la riga per nome.

## Problemi aperti

- **Pagina Schema colori lenta da disegnare**: costruisce tutte le ~190 righe con 16 campioni di
  colore a ogni frame (13-28 ms su llvmpipe, contro ~1 ms delle altre pagine). Proposta: una lista
  virtualizzata o un solo disegno per i campioni di una riga. Non fatto perché cambia lo
  scorrimento della pagina rispetto a Tabby: vorrei il tuo parere.
- **`cat` più lento di stamattina** (1,18× contro 0,91×). Alacritty è rimasto uguale. Può essere
  rumore del carico; un confronto A/B con il binario di stamattina è pronto e va ripetuto a
  macchina libera.
- Avvio a freddo e memoria per tab da rimisurare nel prossimo giro.
- Task 13 (kit di benchmark per Windows) ancora da fare.

## Decisioni per te

- **Ctrl-Space (Mostra/nascondi finestra) è diverso da Tabby.** Tabby lo cattura sempre, in
  tutto il sistema. DuskTerm lo cattura solo se la finestra è agganciata a un bordo o se hai
  impostato tu il tasto (pagina Tasti rapidi o import da Tabby). Altrimenti Ctrl-Space arriva al
  terminale (NUL per Emacs e readline) e non c'è nessun thread in più. Se vuoi il comportamento di
  Tabby, basta dirlo.
- Su Wayland non c'è tasto globale né posizionamento: il tasto interno alla finestra la minimizza
  soltanto (tua decisione precedente).
- Tutte le altre scelte autonome sono in `docs/AUTONOMOUS-DECISIONS.md`.
