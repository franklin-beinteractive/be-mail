# AI in BE-Mail - onderzoek en plan

**Opgesteld:** 2026-12-07. Status: fase 0-2 gebouwd op 2026-12-07 (zie
`docs/STATUS.md`), behalve "herschrijven in het opstelvenster". Fase 3 en 4
staan nog open.

Doel: items sneller oppakken. De AI leest mee, bereidt werk voor (concepten,
taken, afspraken, samenvattingen) en de gebruiker beslist met één klik. De AI
**verstuurt nooit iets** (zie CLAUDE.md) en voert geen acties uit op basis van
wat er in een mail staat.

---

## 1. Wat er nu al is

| Onderdeel | Waar | Bruikbaar voor AI |
|---|---|---|
| Knop "AI-antwoord" met stijlen (zakelijk/prive/kort, eigen stijlen) | `claude.rs`, `MailView.tsx` `aiReply()`, `settings.ts` `aiSkills` | Basis voor concepten; nu zonder kennis van eerdere mails |
| Claude API-sleutel in de keychain, calls alleen vanuit Rust | `claude.rs` | Blijft zo; uitbreiden tot generieke client |
| Model `claude-opus-4-8` ($5/$25 per 1M tokens) | `claude.rs` | Opus 5.5 is beter én goedkoper ($4/$20) |
| Poller nieuwe mail (elke 60 s, Postvak IN) | `notifier.rs` | Haakje voor achtergrondverwerking |
| Offline cache (SQLite, met body's) + delta-links | `cache.rs` | Plek voor een index van verzonden mail |
| Takenbord met "Taak maken" vanuit mail (titel, project op domein, kolom, opvolgdatum, mail-link) | `todo.rs`, `TaskFromMail.tsx`, `suggestProject()` | Perfect doel voor "taak uit mail"; `note` en `follow_up` bestaan al |
| Kolom "Wacht op klant" | `todo.db` | Koppelen aan "wacht op antwoord"-detectie |
| Gesprek ophalen, "Alles met <bedrijf>" | `graph.rs` `conversation()`, `company_mail` | Context voor concepten en samenvattingen |
| Uitgebreid zoeken (from, datum, bijlage) | `search_advanced` | Doel voor "zoeken in gewone taal" |
| Agenda lezen/maken | `list_events`, `EventDialog` | Afspraak uit mail, vrije tijden voorstellen |

---

## 2. Wat we leren van andere apps

| App | Wat ze doen | Les voor ons |
|---|---|---|
| **Superhuman** (Auto Drafts 2.0) | Detecteert "moet beantwoord worden", schrijft concept inline + in Concepten; stijl **per ontvanger** uit eerder verzonden mail; 2 alternatieven; follow-up-concept vlak voor een herinnering. 40% van de concepten binnen een dag verstuurd, 60% daarvan ongewijzigd. | Per-contact-stijl werkt. Klacht: concepten die "ja" zeggen tegen pitches en afspraken accepteren op rare tijden. |
| **Shortwave** (Ghostwriter) | Haalt de 5-10 meest gelijkende eigen verzonden mails op als voorbeelden. Een door de AI geschreven "stijlprofiel" uit 10 mails werkte "redelijk goed". | Voorbeelden ophalen + profiel = 90% van het effect, zonder fine-tuning. |
| **Fyxer AI** | Vaste categorieën (Te beantwoorden, To do, Ter info, Wacht op antwoord...) als Outlook-categorieën; concepten alleen voor "Te beantwoorden"; leert van bewerkte concepten. | Klacht: "concept goed in 50% van de gevallen" en starre categorieën. Liever minder maar betere concepten. |
| **Copilot in Outlook** | "Prioriteer mijn inbox" met **één regel uitleg per mail**; samenvatten; "Plan met Copilot" maakt uitnodiging met agenda en genodigden uit de thread. | Altijd de reden tonen. Afspraak-uit-mail past bij onze agenda. |
| **Gmail Gemini** | Samenvattingskaart boven lange threads; voorgestelde antwoorden in jouw toon. | Samenvatting bovenaan een gesprek. |
| **Inbox Zero** (open source) | Statussen Te beantwoorden / Wacht op antwoord / Ter info / Afgehandeld met reden; follow-up na 3 werkdagen; "betrouwbaarheid" van concepten instelbaar; oude AI-concepten opruimen; **leert van aanpassingen** (max 3 "herinneringen" per bewerkt concept, per afzender/domein/globaal). Wie al eens mailde, is nooit "koude mail". | Beste bouwvoorbeeld: prompts en aanpak staan in de code. |
| **HEY / SaneBox** | Screener voor nieuwe afzenders, "Later beantwoorden"-stapel; SaneBox kijkt alleen naar headers + gedrag. | Goedkope regels eerst, AI daarna. |
| **Motion / Sunsama / Todoist** | Mail doorsturen → taak met titel, datum, prioriteit; Todoist bewaart een vaste link naar de mail + samenvatting. | Taak = link terug + korte samenvatting + datum. Vage mails geven vage taken: dus voorstel, geen blinde actie. |
| **Notion Mail** | Labels in gewone taal met voorbeeldmatches; **gestopt** in september 2026. | Een losse AI-mailclient is geen doel; de winst zit in de workflow (taken, agenda). |

**Valkuilen die overal terugkomen:** toezeggingen die je nooit deed, urgente
phishing die "belangrijk" wordt, samenvattingen die bedragen/richting omdraaien,
te veel slechte concepten, privacy-zorgen en kosten.

---

## 3. Voorgestelde features

Volgorde = waarde voor "sneller oppakken" gedeeld door risico/werk.

### A. Taak uit mail (voorbeeld 2 van de vraag)
- Bij elke binnenkomende mail bepaalt de triage (zie C) of er werk in zit:
  verzoek, deadline, actie voor jou.
- Zo ja: in het leesvenster een chip **"Taak voorgesteld: <titel>"**. Eén klik
  opent `TaskFromMail` al ingevuld:
  - **titel** (actiegericht, bv. "Offerte hosting aanpassen voor Jansen"),
  - **omschrijving** = beknopte samenvatting in 3-5 bullets + wat er van je
    gevraagd wordt + genoemde bedragen/namen letterlijk,
  - **opvolgdatum**: expliciete deadline uit de mail ("voor vrijdag" → datum),
    anders leeg of een standaard (instelbaar, bv. +2 werkdagen),
  - **project**: bestaande `suggestProject()` (domein + eerdere kaarten), AI
    alleen als die niets vindt,
  - **kolom**: eerste kolom,
  - gekoppelde mail zoals nu.
- Kaart krijgt een klein AI-label; de gebruiker past aan en drukt Enter.
- Optie (instelbaar): bij hoge zekerheid automatisch aanmaken in een eigen
  kolom "Voorstellen", nooit in de gewone kolommen.
- **Kaart volgt het gesprek:** komt er een nieuwe mail in een gesprek dat aan
  een kaart hangt, dan krijgt de kaart een badge "nieuwe reactie" en een regel
  samenvatting; staat de kaart in "Wacht op klant", dan stelt de app voor hem
  terug te zetten naar "Te doen".

### B. Concept klaar bij bekende afzenders (voorbeeld 1 van de vraag)
- **Wanneer:** de triage zegt "Te beantwoorden" **en** de afzender is bekend.
  Voorstel voor "bekend": je hebt in de laatste 12 maanden minstens 2 keer
  naar dit adres gemaild (lokale index, zie D). Niet bij nieuwsbrieven,
  no-reply, alleen-CC, uitgesloten afzenders of versleutelde mail.
- **Wat:** een concept in de stijl die je bij **deze** contactpersoon gebruikt.
  In het leesvenster een kaart "Concept klaar" met de tekst; knoppen
  *Openen in opstelvenster* / *Korter* / *Formeler* / *Andere versie* /
  *Weggooien*. Openen gaat via de bestaande `buildReply()` + handtekening.
- **Inhoudelijke veiligheid:** het concept doet geen toezeggingen (prijzen,
  data, "ja") die niet uit jouw eerdere mails of de thread blijken; waar
  informatie ontbreekt komt een duidelijke plek `[datum invullen]`. Vraagt de
  mail een afspraak, dan stelt het concept tijden voor uit je echte agenda
  binnen werktijden.
- **Bewaard:** standaard alleen lokaal (in BE-Mail), zodat Outlook niet
  volloopt met AI-concepten. Optioneel: ook als echt concept in Outlook
  (Graph `createReply` + PATCH body, zichtbaar op telefoon). Nooit verzenden.
- Nieuwe mail in hetzelfde gesprek → oud concept vervalt en wordt vervangen.
  Ongebruikte concepten na 7 dagen weg.

### C. Triage: wat moet ik met deze mail?
- Elke nieuwe mail krijgt een status met **één zin uitleg**:
  **Te beantwoorden** / **Actie (taak)** / **Ter info** / **Afgehandeld** /
  **Nieuwsbrief of reclame**.
- Filter "Te beantwoorden" bovenaan de mappenlijst, met teller. Optioneel
  wegschrijven als Outlook-categorie, zodat Outlook op de telefoon het ook ziet.
- Goedkope regels vóór de AI: `List-Unsubscribe`/bulk-headers, no-reply,
  alleen CC, Focused/Other van Microsoft (`inferenceClassification`),
  uitsluitlijst. Wie je al eerder mailde is nooit "reclame".
- Urgentie telt pas mee bij een vertrouwde afzender (tegen phishing).

### D. Leren hoe jij met een klant communiceert
Drie lagen, oplopend in complexiteit (gebaseerd op Shortwave, Superhuman en
Inbox Zero):
1. **Voorbeelden:** lokale index van je verzonden mail (laatste 12 maanden,
   alleen jouw eigen tekst via Graph `uniqueBody`, dus zonder aangehaalde
   historie). Bij een concept gaan de laatste 5 antwoorden aan **dit adres**
   mee (geen match: hetzelfde domein; dan globaal). Onderzoek laat zien dat
   "laatste N aan deze persoon" net zo goed werkt als slim zoeken.
2. **Stijlprofiel per contact** (vanaf 5 mails, anders per domein, anders
   globaal): aanhef ("Hoi Piet" / "Beste heer Jansen"), je/u, lengte, toon
   (zakelijk / vriendelijk / direct), afsluiting, emoji, vaste zinnen.
   Zichtbaar en **bewerkbaar** in een nieuw paneel "Schrijfstijl" bij de
   afzender ("altijd u", "nooit emoji"). De bestaande stijlen
   (zakelijk/prive/kort) blijven als handmatige overschrijving.
3. **Leren van aanpassingen:** verstuur je een mail die uit een AI-concept
   kwam, dan vergelijkt de app concept en verzonden tekst en haalt er max. 3
   blijvende lessen uit ("bij Jansen altijd projectnummer noemen"), per
   contact, domein of globaal. Die lessen staan in hetzelfde paneel en zijn
   te verwijderen.
- **Meten:** in Instellingen: % concepten gebruikt, % ongewijzigd verstuurd,
  gemiddeld % aangepast. Zo zie je of het beter wordt.
- Geen fine-tuning: te zwaar en onnodig voor dit volume.

### E. Samenvatten
- Gesprek met 3+ berichten of een lange mail: kaart "Samenvatting" bovenaan
  (wie wil wat, besluiten, open vragen). Namen, bedragen en data letterlijk.
- "Bijpraten": meerdere ongelezen berichten in één gesprek → wat is er
  veranderd sinds je laatste reactie.
- Op aanvraag (knop) om kosten te beperken; automatisch alleen als triage al
  draait.

### F. Wacht op antwoord en opvolgen
- Mail die jij verstuurt met een vraag of verzoek → status "Wacht op
  antwoord". Komt er na N werkdagen (standaard 3) niets, dan een melding +
  klaarstaand herinneringsconcept.
- Koppeling met het bord: optie om zo'n mail direct als kaart in
  "Wacht op klant" te zetten; reageert de klant, dan zie je dat op de kaart
  (zie A).

### G. Afspraak uit mail
- Mail met een afspraakverzoek of datum → chip "Afspraak maken": opent
  `EventDialog` met titel, datum/tijd, locatie, deelnemers en de mail als
  notitie. Bij "wanneer kun je?" een concept met 2-3 vrije tijden uit de agenda.
  Uitnodigingen versturen blijft een bewuste klik van de gebruiker.

### H. Ochtendoverzicht
- Bij de eerste start van de dag: agenda van vandaag, kaarten die vandaag of
  te laat zijn (bestaat al in `DueTasks`), top "Te beantwoorden" met concept
  klaar, en "wacht op antwoord" die over tijd zijn. Eén scherm, alles
  klikbaar.

### I. Kleinere helpers (snel te bouwen, los van de achtergrondverwerking)
- In het opstelvenster: herschrijven (korter, vriendelijker, formeler,
  vertalen NL/EN) op selectie of hele tekst.
- Controle vóór verzenden (lokaal + AI, uit te zetten): "bijlage genoemd maar
  niet toegevoegd", "je noemt een datum/bedrag, klopt dat?". Alleen een
  waarschuwing, nooit blokkeren.
- **Zoeken in gewone taal:** "offerte van Jansen vorige maand met bijlage" →
  Haiku zet het om in de velden van het bestaande uitgebreide zoeken.
- **Regels in gewone taal:** "facturen van X naar map Boekhouding" → voorstel
  voor een Outlook-regel (bestaande regels-functie) met voorbeeldmatches.

### Bewust niet (nu)
- Automatisch verzenden, automatisch uitnodigingen beantwoorden.
- Bijlagen (PDF's) naar de AI sturen: pas later, apart aan te zetten.
- Embeddings/vectorzoeken: "laatste mails aan dit adres" + SQLite FTS5 is
  genoeg voor dit doel; ONNX-runtime maakt de installer flink groter.
- Microsoft To Do-sync (bewust eerder niet gebouwd).

---

## 4. Techniek

### Modellen en kosten (prijzen december 2026, per 1M tokens in/uit)

| Taak | Voorstel | Prijs | Geschat |
|---|---|---|---|
| Triage + taakvoorstel per mail | Claude Haiku 5.5 (`claude-haiku-5-5`), effort low, structured output | $0.10 / $0.50 | ~$0.0004 per mail; 100 mails/dag ≈ $1,20 per maand |
| Concept schrijven | Claude Opus 5.5 (`claude-opus-5-5`) of Sonnet 5.5 (`claude-sonnet-5-5`) | $4/$20 resp. $2/$10 | ~$0.045 resp. ~$0.022 per concept; 20 per werkdag ≈ $20 resp. $10 per maand |
| Stijlprofielen opbouwen | Haiku of Sonnet, eenmalig + periodiek | | Enkele centen tot ~$0.20 eenmalig |
| Samenvatting op aanvraag | Haiku 5.5 (lange threads: Sonnet) | | < $0.01 |

- **Prompt caching**: vaste systeemprompt + stijlprofiel vooraan met
  `cache_control`, daarna de variabele mail. Geen tijdstempels in het vaste deel.
- **Structured outputs** (`output_config.format` met JSON-schema, enums voor
  status) voor triage en taakvoorstel: altijd geldig, nooit vrije acties.
- **Kostenbewaking**: verbruik per call loggen (`usage`), teller in
  Instellingen ("deze maand $3,40"), maandlimiet waarboven de
  achtergrondverwerking stopt.
- Bestaand `aiReply` meteen naar `claude-opus-5-5` (beter en 20% goedkoper);
  let op: thinking is daar altijd aan, effort expliciet zetten.

### Architectuur
- `claude.rs` wordt een generieke client: `complete(model, system, messages,
  schema?, effort)` met caching, foutafhandeling in mensentaal (bestaat al) en
  usage-logging. Geen tools: de AI kan alleen tekst/JSON teruggeven.
- Nieuwe Rust-module `ai.rs` + eigen database `%APPDATA%\BE-Mail\ai.db`
  (los van `cache.db`, dus in één keer te wissen):
  - `sent_index` (account, message_id, adres, domein, verzonden, eigen tekst)
    met FTS5 (`unicode61 remove_diacritics 2`),
  - `triage` (message_id, status, reden, samenvatting, taakvoorstel-JSON,
    afspraakvoorstel-JSON, model, kosten),
  - `draft` (message_id, conversation_id, tekst, status, aangemaakt, verstuurde
    tekst, edit-afstand),
  - `style_profile` (scope contact/domein/globaal, profiel, bijgewerkt),
  - `memory` (scope, soort, tekst, bron),
  - `usage` (datum, model, tokens, kosten).
- **Wachtrij in Rust**: `notifier.rs` meldt nieuwe mail → regels-filter →
  Haiku-triage → (bekend + te beantwoorden) concept → event `ai-updated` naar
  de webview. Bij opstarten: inhalen voor ongezien Postvak IN van max. 48 uur.
  Max. 2 gelijktijdige calls. Alleen zolang de app draait (geen server nodig).
- Verzonden-index: Graph delta op `sentitems` met `$select=uniqueBody,...`;
  IMAP: de Verzonden-map. Graph-webhooks vragen een publieke server en vallen
  af; pollen past ruim binnen de limieten (10.000 calls per 10 min).
- Frontend: chips/kaarten in `MailView`, paneel "Schrijfstijl",
  Instellingen-tab "AI" (aan/uit per account, per feature, model, limiet,
  uitsluitlijst, statistieken).

### Veiligheid (prompt-injection)
Een mail is onbetrouwbare invoer; een aanvaller kan er instructies in
verstoppen (bewezen tegen Claude Haiku in tests van Forcepoint).
- Nooit verzenden, nooit acties zonder klik. AI levert alleen voorstellen.
- Geen tools in triage/concept-calls; output via JSON-schema.
- Alleen **zichtbare** tekst naar de AI: verborgen tekst (display:none,
  witte/minitekst, commentaar, zero-width tekens) eruit. Aanhaken bij
  `sanitizeEmail()`/`htmlToText()`.
- Mail in duidelijke `<untrusted_email>`-blokken; systeemprompt zegt dat
  instructies daarin inhoud zijn. Veld `verdachte_instructies` → waarschuwing.
- Concept-ontvangers controleren: Reply-To anders dan From → markeren.
- AI-output als platte tekst renderen (CSP blijft streng, zie gotcha 5).

### Privacy / AVG
- AI staat standaard **uit**; aanzetten per account met uitleg wat er naar
  Anthropic gaat.
- De houder van de API-sleutel is verwerkingsverantwoordelijke, Anthropic
  verwerker (DPA met SCC's zit in de Commercial Terms). BE-Mail zelf zit niet
  in de dataketen: de Rust-kern praat rechtstreeks met Anthropic.
- API-data wordt niet gebruikt voor training; bewaartermijn max. 30 dagen
  (Batches 29 dagen, daarom geen Batches voor mailinhoud zonder extra keuze).
- **Geen EU-dataresidentie** bij Anthropic zelf (alleen `global`/`us`). EU-
  verwerking kan alleen via AWS Bedrock (eu) of Google Vertex (EU): later
  eventueel als tweede "provider", vraagt dan AWS/GCP-gegevens.
- Uitsluitlijst (afzenders, domeinen, mappen, categorieën), nooit bijlagen,
  alleen `uniqueBody` i.p.v. hele threads waar kan, optioneel IBAN/BSN/
  telefoon maskeren. "Wat is er verstuurd"-log lokaal in te zien en te wissen.

---

## 5. Fasering

| Fase | Inhoud | Waarom eerst |
|---|---|---|
| **0. Fundering** | Generieke Claude-client (structured output, caching, usage), `ai.db`, Instellingen-tab AI (opt-in, uitsluitlijst, limiet), zichtbare-tekst-filter, model naar Opus 5.5 | Alles bouwt hierop |
| **1. Op aanvraag** | Verzonden-index; bestaande "AI-antwoord" gebruikt voortaan je eerdere mails aan dit adres; knop "Taak uit mail" vult `TaskFromMail` in (samenvatting, datum); samenvatting op aanvraag; herschrijven in opstelvenster | Direct nut, laag risico, valideert prompts zonder achtergrondkosten |
| **2. Achtergrond** | Triage bij binnenkomst (statussen + reden + filter "Te beantwoorden"); taakvoorstel-chip; stijlprofielen + paneel Schrijfstijl; **automatisch concept bij bekende afzenders** | Het eerste voorbeeld uit de vraag |
| **3. Workflow** | Kaart volgt gesprek, wacht op antwoord + opvolgconcept, afspraak uit mail met vrije tijden | Koppelt mail, bord en agenda |
| **4. Leren en meten** | Lessen uit aanpassingen, statistieken, betrouwbaarheidsniveau concepten, ochtendoverzicht, zoeken/regels in gewone taal | Pas zinvol met gebruiksdata uit fase 2 |

Testen: met nepdata in de browser-harness en met de echte mailbox alleen
lezen + concepten maken. **Nooit** een concept verzenden tijdens testen.

---

## 6. Open vragen

Beantwoord op 2026-12-07: 1 alleen in BE-Mail; 2 ja, collega's tellen mee;
3 alleen op eigen klik; 4 en 5 kiesbaar in Instellingen > AI (model,
achtergrondverwerking aan/uit per account, uitsluitlijst per adres of
domein); 6 eerst alleen Office 365. Vraag 7 staat nog open.

1. Concepten alleen in BE-Mail tonen, of ook als echt concept in Outlook
   (zichtbaar op de telefoon, maar Concepten-map loopt vol)?
2. Is "bekend" = minstens 2 keer zelf naar dit adres gemaild in 12 maanden?
   Collega's op het eigen domein ook?
3. Taken: alleen voorstel (1 klik), of bij hoge zekerheid automatisch in een
   kolom "Voorstellen"?
4. Model voor concepten: Opus 5.5 (~$20/maand bij 20 per werkdag) of Sonnet 5.5
   (~$10)? Of kiesbaar in Instellingen?
5. Mag klantmail naar Anthropic (VS-verwerking, geen EU-optie bij de directe
   API)? Zijn er klanten/domeinen die altijd uitgesloten moeten worden?
6. IMAP-accounts meteen meenemen, of eerst alleen Office 365?
7. Ochtendoverzicht en triage-categorieën ook naar Outlook terugschrijven?
