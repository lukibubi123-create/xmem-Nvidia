# Diagnose: 16-Byte-Ausrichtung von Raw-Buffer-Views

## Status

- Diagnose-Branch: `diagnostic/aligned-raw-view-copy`
- Basis: `feature/8gb-vram-budget-governor`
- Ziel: eine korrekte, view-spezifische Host-Copy für Raw-SRVs und Raw-UAVs portieren.
- Status dieses Commits: Bestandsaufnahme und Testplan; **noch kein Fix implementiert und kein Testlauf gestartet**.
- `main`, der Feature-Branch und PR #24 bleiben unverändert.

## Problem und API-Vertrag

D3D12 verlangt für die Startposition einer Raw-SRV-/Raw-UAV-View eine 16-Byte-Ausrichtung. Eine bloße 4-Byte-Ausrichtung des Shader-Zugriffs ersetzt diese Descriptor-Anforderung nicht. Das Problem betrifft die Adresse, auf die der Host-Descriptor zeigt, nicht nur den Byte-Offset, den der Shader anschließend liest.

## Relevanter Stand im Diagnose-Ausgangsbranch

### Descriptor-Erzeugung: `crates/victory-gpu/src/descriptor/host.rs`

- `buffer_copy(view)` ermittelt den Shadow über den gesamten Buffer (`buffer_extent`) und leitet die View über `view_home(...)` weiter. Das ist wichtig: Descriptor-Erzeugung und Draw-Vorbereitung müssen denselben Shadow auswählen.
- `raw_window(...)` wandelt eine strukturierte View nur dann in eine Raw-View um, wenn der berechnete Startoffset bereits modulo 16 ausgerichtet ist und die Byte-Länge ein Vielfaches von vier ist.
- `buffer_view_ok(...)` lehnt Raw-Views ab, deren `FirstElement * 4` nicht durch `RAW_ALIGN` teilbar ist.
- `twin_window(...)` kann für einen Twin-Descriptor den Beginn auf die vorherige 16-Byte-Grenze abrunden und den Byte-Bias berechnen.
- `move_raw(...)` versucht, einen passenden Descriptor nachträglich auf die tatsächliche Adresse zu verschieben. Das ist ein eigener Twin-Pfad und kein Ersatz für eine konsistente Host-Copy des eigentlichen SRV-/UAV-Descriptors.
- In `buffer_srv` ist der zweite `else if let Some(twin) = twin`-Zweig logisch unerreichbar, weil direkt davor bereits `if let Some(twin) = twin` steht. Dieser bekannte Twin-Fehler ist separat in Diagnose-PR #24 behandelt; er ist nicht der aligned-copy-Fix.
- `buffer_uav` hat einen parallelen Descriptor-Aufbau und muss zusammen mit SRV betrachtet werden.

### Refresh und Shader-Schreibzugriffe

- `draw.rs::readable_inner` ruft `descriptor::host::buffer_copy(view)` auf, aktualisiert den ermittelten Shadow mit `shadow.refresh(list, address, len)` und registriert bei UAVs anschließend `shadow.gpu_writes(list, address, len)`.
- `host.rs::HostList::defer_refresh` dedupliziert Refreshes pro Shadow/Adresse/Länge, hält Place-Shadows bis zum Reset der GPU-Liste am Leben und plant für normale Shadows einen `Step::Refresh`.
- `HostList::defer_placed_write` registriert Schreibbereiche für direkt platzierte Speicherbereiche. Es ist keine allgemeine Copy-back-Implementierung für eine zusätzliche, separate View-Copy.
- `Shadow` verwaltet sowohl die CPU-seitige Kopie als auch – abhängig vom Speicherpfad – die GPU-seitige Ressource. Refresh, GPU-Schreibsuche und Lebensdauer dürfen deshalb nicht durch eine isolierte zusätzliche Allokation auseinanderlaufen.

## Warum PR #3540 nicht blind übernommen wird

Die Referenz aus dem neueren VIctory-Projekt verwendet eine weiterentwickelte Infrastruktur für exakte View-Copies und deren Wiederverwendung. Diese Infrastruktur ist im aktuellen Fork nicht deckungsgleich vorhanden. Insbesondere darf eine neue View-Copy nicht nur im Descriptor-Code erzeugt werden: Sie muss initial mit Titel-Speicher befüllt, vor GPU-Lesezugriffen aktualisiert, nach UAV-Schreibzugriffen korrekt zurückgeführt und bis zum Ende aller GPU-Listen/Descriptor-Verwendungen gehalten werden.

Ein bloßes Abrunden von `FirstElement` oder ein neues `shared_buffer` ohne diese Datenwege wäre kein sicherer Fix.

## Portierungsplan

1. **Referenz abgleichen:** genaue Semantik der aktuellen Upstream-Implementierung für SRV, UAV, Refresh, Writeback, Pooling und Lebensdauer erfassen. Nicht nur den älteren Helper isoliert portieren.
2. **View-Copy-Modell festlegen:** eindeutige Zuordnung von Original-Shadow und ausgerichteter View-Copy; gleiche Auswahl für Descriptor-Aufbau und Draw-Vorbereitung.
3. **Initialisierung/Refresh:** den vollständigen benötigten View-Bereich in die ausgerichtete Copy übertragen; Refreshes pro Liste korrekt deduplizieren.
4. **UAV-Writeback:** GPU-Änderungen aus der View-Copy in den korrespondierenden Originalbereich zurückführen, ohne benachbarte Bytes zu überschreiben.
5. **Lebensdauer und Synchronisation:** Copy und Ressourcen über Descriptor-Slot-Recycling und GPU-Listen hinweg halten; keine Wiederverwendung, solange GPU-Arbeit darauf zugreifen kann.
6. **Gezielte Tests:** Offsets 0, 4, 8 und 12; SRV und UAV; Sentinel-Bytes vor/nach der View; strukturierte Views, die in Raw-Views umgewandelt werden; mehrere Views desselben Buffers; wiederholte Refreshes und UAV-Writeback.
7. **CI:** zuerst gezielte Unit-/Host-Tests, danach vollständige Windows-GPU-Testmatrix. Vorhandene bekannte Fehler getrennt ausweisen.

## Bekannte Test-Baseline

Die zuvor untersuchte vollständige Feature-Branch-Suite war nicht grün. Die sechs bekannten Fehlschläge waren:

- `indirect::tests::host_list_reuses_and_grows_scratch_across_submissions`
- `indirect::tests::host_list_window_executions_need_no_barrier_of_their_own`
- `resource::tests::buffer_data_reaches_the_host_texture`
- `pipeline::host::tests::a_mesh_pipeline_loads_from_the_library`
- `pipeline::host::tests::depth_bounds_pipeline_loads_and_filters_draws`
- `watch::tests::the_rest_of_the_one_asking_has_a_number_of_its_own`

Der exakte Upstream-Baseline-Lauf war ebenfalls nicht grün. Diese Fehler sind daher vorerst als bekannte Baseline-Probleme zu behandeln und nicht automatisch dem Alignment-Fix zuzurechnen.

## Teststatus / Freigabekriterium

**Noch kein Test läuft.** Ein Testlauf wird erst als gestartet gemeldet, wenn ein konkreter CI-Run oder lokaler Testprozess nachweislich gestartet wurde. Ein Fix gilt nicht als fertig, nur weil er kompiliert: SRV- und UAV-Pfade, Dateninitialisierung, Refresh, Writeback und Lebensdauer müssen zusammen geprüft sein.


## Vertiefter Abgleich mit Referenz-PR #3540

Die Referenz-PR-Diffansicht ist inzwischen ausgewertet: [VIctory PR #3540 – Files changed](https://gf.openbay.app/Marvisak/VIctory/pulls/3540/files).

Daraus ist die entscheidende Semantik jetzt klarer:

- `copy_alignment(element, raw)` wählt `max(element, D3D12_RAW_UAV_SRV_BYTE_ALIGNMENT)` für Raw-Views und sonst die Elementgröße.
- `view_raw(view)` erkennt zusätzlich Constant-Buffer-Views als raw, weil `make` diese hostseitig als Raw-Views erzeugt.
- `buffer_srv`, `buffer_uav` und `view_copy` müssen dieselbe Ausrichtungsentscheidung verwenden. Nur so wird exakt die Copy aktualisiert/zurückgeschrieben, auf die der Descriptor zeigt.
- Der Referenz-Patch umfasst in `host.rs` nur 77 Zeilen netto, setzt aber ausdrücklich `shadow::for_view` voraus. Genau diese API bzw. das dazugehörige Exact-Copy-Modell fehlt in unserem Ausgangsbranch. Der kleine Host-Patch ist deshalb **nicht** direkt portierbar.

### Verifizierungsstand der Referenz

Die Referenzseite dokumentiert unter anderem:
- Windows-CPU-/WARP-Tests für die Alignment-Auswahl,
- einen unabhängigen Linux/Wine/NVIDIA-Test mit RTX 4060 Laptop und acht GPU-Dispatch-/Readback-Fällen für Raw-SRV/UAV-Offsets 4/8/12 plus 16-Byte-Kontrolle,
- ausdrücklich keine Stock-vkd3d- oder Native-Windows-NVIDIA-Zertifizierung dieses letzten GPU-Laufs.

Diese Ergebnisse sind Referenznachweise, keine Tests unseres Forks und keine Tests auf deinem Rechner.

### Zugriffshindernis und Konsequenz

Der GitHub-API-Zugriff auf `Marvisak/VIctory` und den bekannten `fxceless/victory-fork`-Mirror antwortet derzeit mit HTTP 451 (Repository access blocked / DMCA). Die Gitea-Mirrorseite liefert die PR-Beschreibung und den Host-Datei-Diff, aber nicht die fehlende Implementierung von `shadow::for_view` samt Lebensdauer-/Writeback-Infrastruktur.

Daher wird kein unvollständiger Fix eingespielt und kein CI-Lauf nur für einen Dokumentations- oder Scheinpatch gestartet. Der nächste belastbare Schritt ist, eine zugängliche Quelle für die Exact-Copy-Infrastruktur bzw. den vollständigen Quellstand zu beschaffen und deren Semantik gegen unsere `Shadow`-/`HostList`-Implementierung abzugleichen.

**Aktueller Branch-Stand:** Dokumentation erweitert; Produktionscode unverändert; **kein Test gestartet**.
