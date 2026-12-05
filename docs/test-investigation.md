# Unit-Test Investigation

## Einleitung / Arbeitshypothese

Wir vermuten, dass im NVIDIA-Fork Tests geändert wurden, deren Erwartungen im Produktionscode teilweise nicht erfüllt werden. Diese Vermutung ist die Ausgangshypothese, nicht das vorweggenommene Ergebnis. Wir prüfen für jeden roten Test anhand von Git-Historie, API-Vertrag und tatsächlichem Erzeugungspfad, ob Test oder Implementierung falsch sind – oder ob eine bewusste NVIDIA-Abweichung vorliegt.

## Untersuchungsregeln

Für jeden roten Test dokumentieren wir:

1. **Testabsicht:** Welche Invariante soll geschützt werden?
2. **Historie:** Woher kommen Test und Implementierung? Wann und warum wurden sie geändert?
3. **Technischer Vertrag:** Was verlangen D3D12/Vulkan, Treiber und Projektarchitektur?
4. **Fehlerursache:** Produktionscode, Test-Fixture, veraltete Erwartung oder CI-/Umgebungsproblem?
5. **Entscheidung:** Code korrigieren, Test korrigieren, Verhalten bewusst ändern oder offenlassen – mit Begründung.

Keine Tests pauschal deaktivieren. Keine Produktionsänderung allein aufgrund eines roten Tests. Die Feature-Branch bleibt während der Untersuchung unverändert.

## Laufzeit-Zielplattform: Linux + Wine/Proton + Vulkan-Layer

Wichtige Einordnung für alle folgenden Bewertungen: **Das NVIDIA-Projekt ist kein Windows-NVIDIA-Port. Es ist ausdrücklich ein Linux-Projekt.** Der README beschreibt, dass NVIDIA-Treiberspeicher über dma-buf exportiert, per `mremap` an die Titel-Adressen gelegt und über `nvidia/um-layer/` mit Sparse Buffers in die GPU-Sicht eingebunden wird. Der Vulkan-Layer ist laut README zwingend; ohne ihn startet der xmem-Pfad nicht. Windows ist ausdrücklich keine Zielplattform. Siehe [NVIDIA-README](https://github.com/CrumbleCode/VIctory-xmem-Nvidia#how-it-gets-past-the-memory-wall).

Das Parent-Projekt verfolgt denselben Linux-/Wine-/vkd3d-proton-Ansatz, ursprünglich mit AMD/RADV statt NVIDIA-Layer. Proton ist die getestete Laufzeit; der Parent-README erlaubt alternativ System-Wine, baut aber weiterhin vkd3d-proton. Für unsere Untersuchung ist deshalb nicht „native Windows mit NVIDIA“ die Referenz, sondern die tatsächliche Übersetzungskette **D3D12-Anwendung → Wine/vkd3d-proton → Vulkan → NVIDIA Vulkan-Treiber + xmem-Layer**.

Die GitHub-Windows-CI ist trotzdem nützlich, um Rust-Unit-Tests reproduzierbar auszuführen. Sie bildet aber weder diese Linux-Laufzeitkette noch den NVIDIA-Vulkan-Layer ab. Ein Windows-CI-Fehler beweist daher zunächst nur eine fehlerhafte Test-/Code-Invariante in diesem Testprozess – nicht automatisch einen Fehler im realen Linux-GPU-Pfad.

## Baseline: Upstream ist nicht grün

Getestet wurde der unveränderte Quellcode des NVIDIA-Upstreams auf Windows GitHub Actions:

- Repository: [CrumbleCode/VIctory-xmem-Nvidia](https://github.com/CrumbleCode/VIctory-xmem-Nvidia)
- getesteter Upstream-Commit: [`fe249f4e1d30180a083fa351176615d5a15868a8`](https://github.com/CrumbleCode/VIctory-xmem-Nvidia/commit/fe249f4e1d30180a083fa351176615d5a15868a8)
- CI-Lauf: [Upstream-Baseline – Windows](https://github.com/lukibubi123-create/xmem-Nvidia/actions/runs/47460027292)
- Testkommando: `cargo test -p victory-gpu --lib -- --test-threads=1 --nocapture`

Der Lauf scheiterte. Vier Tests aus `descriptor::host` meldeten Assertions; anschließend endete der Prozess beim Test `descriptor::tests::views_die_with_their_resource` mit Windows-Status `0xc0000005 (STATUS_ACCESS_VIOLATION)`. Der Prozessabbruch bedeutet, dass dies **keine vollständige Liste aller Upstream-Fehler** ist.

## Descriptor-Cluster

### A. Drei Raw-Alignment-Tests

Fehlgeschlagene Tests:

- `a_structured_view_made_raw_passes_the_host_check`
- `raw_twins_show_the_views_bytes`
- `views_off_their_elements_are_told`

#### Historie

Das NVIDIA-Repository ist laut GitHub-Metadaten ein Fork von [`lobomfz/VIctory-xmem`](https://github.com/lobomfz/VIctory-xmem). Der NVIDIA-Fork wurde am 1. Dezember 2026 initial importiert ([Commit `dd73a0e`](https://github.com/CrumbleCode/VIctory-xmem-Nvidia/commit/dd73a0e4e45a1cf7c98c92e5ead125ff6258af09)).

Im Parent-Repository lässt sich die Entwicklung der Alignment-Logik nachvollziehen:

- In einem älteren Parent-Stand war `raw_align()` dynamisch: `4`, wenn `um::on()` wahr war, sonst `16`. `um::on()` gab dort `get().is_some()` zurück – also ob der Unified-Memory-Pfad initialisiert war. Die damalige UM-Implementierung beschreibt sich als AMD/RADV-Pfad.
- Im Stand des Commits [`2773fdfa`](https://github.com/lobomfz/VIctory-xmem/commit/2773fdfa6df579afc47b5a4a3912458dd453ef36) war daraus `RAW_ALIGN = 4` geworden.
- Die zugehörigen Tests erwarteten zu diesem Zeitpunkt weiterhin 16-Byte-Verhalten.
- Am 2. Dezember wurde diese Änderung als [PR #191](https://github.com/lobomfz/VIctory-xmem/pull/191) eingereicht und gemergt (Commit [`06589c54`](https://github.com/lobomfz/VIctory-xmem/commit/06589c54e3c881397db6e6c310515e803f97a9c4)). Der PR-Titel lautet „tests: exercise dword-aligned views and explicit texture wakeups“. Es war ausdrücklich ein **Test-only-Patch**, keine Änderung der Produktionsimplementierung.

Die PR-Beschreibung nennt den konkreten Anlass: Auf dem damaligen Basis-Commit `d044248` schlugen unter dem Linux-Stack des Forks fünf Descriptor-Tests fehl. Der Patch sollte die drei Ursachen in den Tests abbilden, ohne Produktionscode zu ändern. Für die Alignment-Tests heißt es ausdrücklich: „The fork uses four-byte raw alignment.“ Die Fälle wurden deshalb so umgestellt, dass gültige Dword-Offsets akzeptiert und nicht auf Dword-Grenzen liegende Offsets abgelehnt werden.

Der Autor dokumentiert auch den Umfang der Validierung: Auf einer **RX 7900 XT mit Wine 11.22 und dem Fork-eigenen vkd3d-proton** lief die Teilmenge `descriptor::host::tests` vor dem Patch mit 26 bestanden / 5 fehlgeschlagen und danach mit 32 bestanden / 0 fehlgeschlagen. **Windows und andere Treiber wurden ausdrücklich nicht getestet.** Es gibt im PR keine Review-Kommentare oder weitere Diskussion, die eine breitere API-Kompatibilität belegen.

Damit ist der Grund für das „Lockern“ der Tests jetzt belegt: Die Tests wurden an das bereits vorhandene 4-Byte-Verhalten des Forks und an das beobachtete Linux-/vkd3d-proton-Verhalten angepasst, damit die Descriptor-Testgruppe auf der getesteten AMD-Karte besteht. Es war keine nachgewiesene Korrektur eines D3D12-Vertrags und auch kein NVIDIA-Hardware-Test.

Beispiele aus diesem Test-Update:

- `raw_window(4, ...)`: von erwartetem `None` auf `Some((1, 500))`.
- `twin_window`: die erwarteten Startpositionen wurden von 16-Byte-Grenzen auf Dword-Grenzen verschoben.
- `off_elements`: mehrere 16-Byte-Erwartungen wurden durch Dword-Erwartungen ersetzt.

Damit ist die frühere Erklärung „der NVIDIA-Fork hat die Tests geändert, aber den Code nicht nachgezogen“ zu grob: Die NVIDIA-Tests sind älter; das Parent-Repository hat sie später an den 4-Byte-Code angepasst. **Ob diese spätere Testanpassung technisch richtig war, ist aber eine andere Frage.**

#### Einordnung der PR-Begründung

Die PR-Begründung erklärt, **warum der Autor die Tests geändert hat**, aber nicht, warum das 4-Byte-Verhalten ursprünglich in die Implementierung kam oder ob es auf nativen Windows-D3D12-Treibern gültig ist. Das getestete System war eine AMD RX 7900 XT unter Linux/Wine/vkd3d-proton – gerade kein NVIDIA-Windows-Test. Die Änderung belegt daher Kompatibilität mit diesem konkreten Stack, nicht mit allen D3D12-Implementierungen.

#### Technischer Gegencheck: D3D12 verlangt 16 Byte für Raw-Views

Microsofts DirectX-Spezifikation dokumentiert für die D3D12-Eingabesemantik ausdrücklich 16 Byte bei Raw-SRV-Offsets. Das ist weiterhin relevant, aber **nicht allein die abschließende Antwort für dieses Projekt**: Die reale Laufzeit ist Wine/vkd3d-proton und übersetzt diese D3D12-Deskriptoren in Vulkan-Deskriptoren. Wir müssen deshalb prüfen, wie vkd3d-proton den Raw-Offset abbildet und ob der NVIDIA-UM-Layer zusätzliche Annahmen oder Anpassungen an dieser Descriptor-Route hat.

Microsofts DirectX-Spezifikation dokumentiert ausdrücklich:

- Bei `D3D12_BUFFER_SRV_FLAG_RAW` muss der Offset 16-Byte-ausgerichtet sein.
- Die relevante Konstante ist `D3D12_RAW_UAV_SRV_BYTE_ALIGNMENT`.
- Die D3D12-Unterlagen führen für Raw SRV/UAV ebenfalls einen 16-Byte-Floor auf.

Quellen:
- [Microsoft DirectX: Revised Create Views – Runtime validation](https://microsoft.github.io/DirectX-Specs/d3d/D3D12RevisedCreateViews.html)
- [Microsoft DirectX: Tight Placed Resource Alignment](https://microsoft.github.io/DirectX-Specs/d3d/D3D12TightPlacedResourceAlignment.html)
- [Microsoft Learn: D3D12_BUFFER_SRV](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/ns-d3d12-d3d12_buffer_srv)

Das ist nicht nur eine theoretische Randbedingung: Im NVIDIA-Fork steht im Kommentar von `buffer_view_ok`, dass Raw-Views bei 16 Byte beginnen müssen. Der Kommentar kann aber aus dem gemeinsamen D3D12-Code stammen und belegt noch nicht, dass die Vulkan-Backend-Route denselben Offset unverändert als Vulkan-Descriptor-Offset verwendet. Auch `twin_window`, `move_raw` und mehrere Kommentare beschreiben diese 16-Byte-Grenze. Der Code verwendet aber `RAW_ALIGN = 4`:

- `raw_window` akzeptiert damit Startoffsets, die nur auf 4 Byte ausgerichtet sind.
- `buffer_view_ok` prüft `first * 4` gegen 4 statt 16.
- `twin_window` richtet die Raw-Kopie auf 4 statt 16 Byte aus.
- `off_elements` verwendet dieselbe 4-Byte-Grenze.

Ein Raw-SRV mit `FirstElement = 1` entspricht einem Byteoffset von 4. Das ist nach dem dokumentierten D3D12-Raw-View-Vertrag nicht 16-Byte-ausgerichtet. Die Parent-Teständerung, die genau diesen Fall akzeptiert, ist deshalb **kein ausreichender Beleg für gültiges D3D12-Verhalten**. Dass die frühere Implementierung 4 Byte ausdrücklich an den aktiven Unified-Memory-Pfad band, ist ein Hinweis auf eine beabsichtigte Sonderbehandlung – aber noch keine Erklärung, wie diese mit der D3D12-API-Anforderung vereinbar sein soll.

**Aktueller Zwischenstand:** Die Historie zeigt: Die Tests wurden bewusst an die 4-Byte-Implementierung angepasst, weil diese im Linux-/Wine-/vkd3d-proton-Stack des Forks auf einer RX 7900 XT verwendet wurde und die strengeren 16-Byte-Tests dort fehlschlugen. Das ist ein konkreter, reproduzierter Grund für die Teständerung auf der tatsächlichen Projektplattform. Microsofts D3D12-Vertrag nennt zwar 16 Byte; wir dürfen daraus aber nicht direkt folgern, dass die 4-Byte-Variante im konkreten Wine/vkd3d-proton/Vulkan-Pfad falsch ist. Entscheidend ist, wie vkd3d-proton die D3D12-FirstElement-Angabe in Vulkan-Descriptor-Offsets und Shader-Adressierung übersetzt – und ob der NVIDIA-Layer diese Route beeinflusst. Das ist noch offen.

Noch zu prüfen: ob alle betroffenen Pfade tatsächlich D3D12-Raw-SRV/UAV-Deskriptoren erzeugen, wie die Unified-Memory-Sonderbehandlung gedacht war und ob ein anderer Offset-/Copy-Schritt die API-Anforderung erfüllt. Erst danach entscheiden wir über `RAW_ALIGN` und die Tests.

### B. TextureQueue-Test: Zeit allein gibt gehaltene Slots nicht frei

Fehlgeschlagener Test: `slots_held_for_lack_of_room_come_back_when_there_is_room`.

Der NVIDIA-Fork erwartete, dass Slots bei Frame 101 wieder fällig werden. Der Produktionscode setzt in `hold()` jedoch `due = u64::MAX`; die Freigabe erfolgt über `room()` oder `wake()`, nicht durch bloßen Zeitablauf.

Derselbe PR #191 beschreibt den Grund explizit: Gehaltene Slots sollen bis zu einem Wake, verfügbarem Room oder einem Rewrite gehalten bleiben. Der Test wurde daher von einer zeitgesteuerten Freigabe bei Frame 101 auf explizites Wake-Verhalten umgestellt. Der PR fügte zusätzlich `held_texture_slots_wake_once_per_frame_and_on_material_demand` hinzu, um Wake-Limits, Same-Frame-Unterdrückung, veraltete/aktuelle Material-Anfragen und das Leeren der Queue zu prüfen.

**Zwischenfazit:** Hier wurde nicht bloß eine Assertion entfernt. Die Teständerung dokumentiert ein explizites Scheduling-Modell, das zur vorhandenen `hold()`-/`wake()`-Implementierung passen soll. Der PR meldet dafür einen erfolgreichen Linux-/Wine-Testlauf; Windows wurde auch hier nicht getestet.

### C. `views_die_with_their_resource`: Access Violation

Der Test verwendet als angebliche Resource einen künstlichen Pointer:

```rust
let resource = 0x7777_0000usize as This;
create_srv(null, resource, std::ptr::null(), a);
```

Der Windows-Pfad von `record()` ruft `records::describe()` auf. Die Resource-Klassifizierung dereferenziert den übergebenen Pointer über `resource::buffer_bytes()` / `resource()`. Der Aufrufpfad ist konkret: `create_srv()` ruft `record()` auf; unter Windows ruft `record()` für SRV/UAVs `records::describe()` auf. Dessen `kind()` prüft einen nicht-null `View::Shader`-/`View::Unordered`-Resource-Pointer über `resource::buffer_bytes()`. `buffer_bytes()` ruft `resource()`, das den Pointer als `Resource` dereferenziert. Der Test-Pointer zeigt auf kein gültiges Resource-Objekt. Damit kann der Test bereits beim ersten `create_srv` einen Access Violation auslösen – bevor die eigentliche Freigabe-/Generationserwartung geprüft wird.

Der Testkörper ist zwischen NVIDIA-Upstream und Parent-Repository identisch. Das ist ein Test-Fixture-/Testpfad-Problem, nicht automatisch ein NVIDIA-spezifischer Produktionsfehler.

Auf unserer Feature-Branch wurde als gezielte Testkorrektur bereits ein echtes internes Test-Buffer-Objekt statt des künstlichen Pointers verwendet. Der unveränderte Upstream-Baseline-Lauf bestätigt, dass der Fehler auch im Upstream vorhanden ist. Diese Korrektur wurde nicht auf die Feature-Branch übertragen oder in den Upstream gemergt.

Offen bleibt, ob `record()`/`describe()` bei ungültigen oder nicht unterstützten COM-Pointern defensiv sein muss, oder ob der Test schlicht eine gültige Resource-Fixture bereitstellen muss. Das ist anhand der COM-Vertragsgrenzen und der Produktionsaufrufer zu entscheiden.

## Weitere bekannte rote Tests außerhalb des Descriptor-Clusters

Der Feature-Branch-Lauf hatte zusätzlich Fehler in:

- `indirect::tests::host_list_reuses_and_grows_scratch_across_submissions`
- `indirect::tests::host_list_window_executions_need_no_barrier_of_their_own`
- `jobs::tests::a_panicking_job_reaches_the_caller`
- `resource::tests::buffer_data_reaches_the_host_texture`
- `pipeline::host::tests::a_mesh_pipeline_loads_from_the_library`
- `pipeline::host::tests::depth_bounds_pipeline_loads_and_filters_draws`
- `watch::tests::the_rest_of_the_one_asking_has_a_number_of_its_own`

Diese sind noch nicht als Upstream-Fehler oder Feature-Regression klassifiziert. Der Upstream-Baseline-Prozess brach im Descriptor-Cluster ab; für diese Tests fehlt daher bislang ein sauberer direkter Upstream-Vergleich.

## Nächste Schritte

1. Raw-View-Erzeugung von `raw_window` bis zum tatsächlichen `CreateShaderResourceView`/`CreateUnorderedAccessView` verfolgen. Prüfen, ob ein 4-Byte-Offset jemals an D3D12 übergeben wird.
2. Historischen Zweck von `raw_align() = 4` im Unified-Memory-Pfad rekonstruieren und mit dem D3D12-Vertrag abgleichen.
3. Für `views_die_with_their_resource` COM-Lebenszyklus und Resource-Registrierung nachvollziehen; entscheiden, ob Test-Fixture oder Produktionscode angepasst werden muss.
4. Danach den nächsten Fehlercluster untersuchen. Für jeden Test Parent-Historie, NVIDIA-Fork-Historie, Produktionscode und Upstream-Baseline getrennt festhalten.
5. Bei Bedarf einen aktualisierten vollständigen Upstream-Lauf mit korrigierter Test-Fixture ausführen, ohne die eigentliche Feature-Branch zu verändern.

## Dokumentationsstatus

Diese Datei ist eine laufende technische Untersuchung. Ein Befund gilt erst als abgeschlossen, wenn Historie, technischer Vertrag und reproduzierbares Verhalten zusammenpassen. Änderungen am Produktionscode werden separat und nur nach nachvollziehbarer Begründung vorgenommen.


## Historischer Grund für die Descriptor-Testanpassung (PR #191)

Der gemergte [PR #191](https://github.com/lobomfz/VIctory-xmem/pull/191) ist die maßgebliche Quelle für die Motivation. Er sagt:

- Fünf Descriptor-Tests schlugen auf Basis `d044248` unter dem Linux-Stack des Forks fehl.
- Es wurden drei Ursachen in den Tests angepasst, ausdrücklich **ohne Produktionscode zu ändern**.
- Die 4-Byte-Raw-Ausrichtung wurde als bestehendes Verhalten des Forks vorausgesetzt.
- Gehaltene Texture-Slots sollten auf Wake, Room oder Rewrite reagieren, nicht allein auf einen späteren Frame.
- Unter vkd3d-proton können nicht-shader-visible Staging-Handles Metadaten-Bits tragen. Deshalb sollte der Test die kopierte Descriptor-Darstellung nicht mehr als rohe Bytes eines Staging-Handles interpretieren, sondern mit einem identischen SRV am shader-visible Ziel vergleichen.
- Gemessen wurde auf RX 7900 XT / Wine 11.22 / Fork-vkd3d-proton: Descriptor-Host-Tests von 26/5 (pass/fail) auf 32/0.
- Windows und andere Treiber wurden laut PR nicht getestet.

**Antwort auf die Frage „Warum haben sie die Tests gelockert?“:** Weil die strengen Tests auf ihrem Linux-/vkd3d-proton-Testsystem fünf Fehler meldeten und sie die Tests an das bereits vorhandene Fork-Verhalten bzw. an die Eigenheiten dieses Stacks anpassen wollten. Die Änderung war test-only. Für Raw-Alignment ist damit noch nicht geklärt, ob 4 Byte auch auf nativem Windows-D3D12 mit NVIDIA-Treibern zulässig sind. Der PR liefert dafür ausdrücklich keinen Nachweis.



#### Korrektur der Plattform-Einordnung

Die vorherige Formulierung, die 4-Byte-Änderung sei vor allem „nicht auf Windows/NVIDIA getestet“, setzt den falschen Zielmaßstab. Das Projekt ist Linux-only; die PR testete genau den Linux-/Wine-/vkd3d-proton-Pfad, wenn auch auf AMD/RADV. Was fehlt, ist ein Test auf dem **NVIDIA-Linux-Pfad mit `nvidia/um-layer`**, nicht ein nativer Windows-Test. Unsere Windows-GitHub-Actions-Läufe sind Unit-Test-Diagnostik, keine Simulation dieses Laufzeit-Stacks.


## Neue Hypothese: NVIDIA 620.73.04 und 32-Bit-Raw-Buffer-Offsets

### Ausgangspunkt

Die NVIDIA-README dokumentiert einen treiberabhängigen Face-Network-Fehler: Unter 620.73 sehen die Lippen vorgeschürzt und nach vorne verschoben aus, unter 615.71.09 nicht. Laut README wurde der Fehler auf die Programme des Face-Netzwerks eingegrenzt. Drei Einzelhypothesen wurden bereits separat getestet und nicht bestätigt: Rundung bei der Übersetzung von 16-Bit-Floats, die 32-Lane-Wave-Formen und der 16-Bit-Typed-Buffer-Pfad.

Zusätzlich gibt es einen konkreten, unabhängigen Befund aus einem anderen VIctory-Codezweig: [PR #542 – „Shaders: keep buffer offsets below 2 GiB“](https://github.com/Marvisak/VIctory/pull/542) beschreibt unter Linux + Wine + vkd3d-proton + NVIDIA 620.73.04 einen Fehler bei Raw-Buffer-Zugriffen. Die dort dokumentierten synthetischen GPU-Tests reproduzieren 32-Bit-Offset-Wraparound: Bei einem Raw-Dwordx4-Zugriff nahe `0xFFFFFFFC` kann die Adressberechnung für eine spätere Komponente in 32 Bit zurück auf einen niedrigen Offset überlaufen, während die Robustness-Prüfung den Zugriff nicht wie erwartet verwirft. Der PR beschreibt außerdem falsche Ergebnisse bei strukturierten Zugriffen mit großen Strides/Indizes. Das ist ein konkreter Treiber-/Shader-Backend-Befund auf derselben Treiberversion wie der Face-Network-Fehler, aber noch kein Nachweis, dass das Face-Network genau diesen Zugriff ausführt.

Quellen:
- [NVIDIA-Fork README – Tested on / Known problems](https://github.com/CrumbleCode/VIctory-xmem-Nvidia)
- [VIctory PR #542 – 32-Bit-Offset-Grenzen und synthetische GPU-Reproduktion](https://github.com/Marvisak/VIctory/pull/542)

### Bezug zu den fehlgeschlagenen Unit-Tests

Die bisher bekannten roten Tests wurden anhand ihrer tatsächlichen Assertions und des jeweiligen Fehlerpunkts eingeordnet:

| Test | Tatsächlicher Fehlerpunkt | Bezug zur 32-Bit-Raw-Offset-Hypothese |
|---|---|---|
| `descriptor::host::tests::a_structured_view_made_raw_passes_the_host_check` | Host-seitige Prüfung, ob eine strukturierte View als Raw-View darstellbar ist | **Indirekt denkbar, aber nicht belegt.** Der Test prüft Alignment/Descriptor-Regeln, nicht große Offsets oder Shader-Arithmetik. |
| `descriptor::host::tests::raw_twins_show_the_views_bytes` | Berechnung des Bytefensters einer Raw-Twin-View | **Indirekt denkbar, aber nicht belegt.** Die geprüften Beispielwerte liegen weit unter 2 GiB; kein 32-Bit-Wraparound wird getestet. |
| `descriptor::host::tests::views_off_their_elements_are_told` | Host-seitige Alignment-/Elementgrenzen | **Kein direkter Bezug.** Die Assertion betrifft die 16-Byte-Grenze, nicht die Breite der Shader-Offset-Arithmetik. |
| `descriptor::tests::views_die_with_their_resource` | Test-Fixture dereferenziert einen künstlichen ungültigen Resource-Pointer und verursacht Access Violation | **Kein erkennbarer Bezug.** Der Absturz liegt im CPU-seitigen Resource-/COM-Pointer-Pfad. |
| `indirect::tests::host_list_reuses_and_grows_scratch_across_submissions` | `indirect_state` liefert `COMMON` statt `INDIRECT_ARGUMENT`; Assertion erfolgt vor der späteren Ausführung | **Kein direkter Bezug.** Resource-State-Verfolgung, nicht das Ergebnis eines Raw-Buffer-Loads. |
| `indirect::tests::host_list_window_executions_need_no_barrier_of_their_own` | Ebenfalls Resource-State-Assertion | **Kein direkter Bezug** aus demselben Grund. |
| `resource::tests::buffer_data_reaches_the_host_texture` | Erwartete zusätzliche `Arc`-Referenz auf die Host-Textur-Kopie fehlt | **Kein erkennbarer Bezug.** Host-seitige Besitz-/Lifetime-Erwartung; kein Shader-Offset. |
| `pipeline::host::tests::a_mesh_pipeline_loads_from_the_library` | Pipeline-Erzeugung/Laden aus der Library | **Nicht belegt.** Könnte allgemein von Shader-/Treiberverhalten abhängen, aber der Fehler ist kein beobachteter Buffer-Read. |
| `pipeline::host::tests::depth_bounds_pipeline_loads_and_filters_draws` | Pipeline-Erzeugung und Filterung | **Nicht belegt.** Kein nachgewiesener Raw-Buffer-Zugriff am Fehlerpunkt. |
| `jobs::tests::a_panicking_job_reaches_the_caller` | Panik-/Worker-Thread-Verhalten | **Kein Bezug erkennbar.** |
| `watch::tests::the_rest_of_the_one_asking_has_a_number_of_its_own` | CPU-seitige Watch-/Zuordnungsinvariante | **Kein Bezug erkennbar.** |

Wichtig: Die beiden `indirect`-Tests enthalten zwar später Compute-Ausführung und Buffer-Zugriffe, aber die dokumentierten fehlgeschlagenen Assertions prüfen bereits vorher den Resource-State. Deshalb wäre es falsch, den Testfehler als Reproduktion des NVIDIA-Offset-Bugs zu bezeichnen.

### Vorläufige Bewertung

1. **Face-Network-Fehler:** Die Hypothese ist plausibel und sollte priorisiert untersucht werden. Gleiche NVIDIA-Treiberversion, Linux/Wine/vkd3d-proton und ein konkret reproduzierter Fehler bei Raw-Offset-Arithmetik bilden eine sinnvolle Verbindung. Noch fehlt der Nachweis, dass die Face-Network-Programme betroffene Raw-/Structured-Buffer-Zugriffe mit entsprechend großen oder überlaufgefährdeten Offsets ausführen.
2. **Descriptor-Cluster:** Die Raw-Alignment-Tests berühren zwar Raw-Views, prüfen aber andere Eigenschaften. 4-/16-Byte-Alignment ist nicht dasselbe wie 32-Bit-Überlauf bei Offsets nahe 4 GiB. Ein Zusammenhang wäre erst belegt, wenn ein konkreter Descriptor-Pfad die problematische Shader-Adressierung erzeugt.
3. **Übrige Unit-Tests:** Nach dem aktuellen Fehlerpunkt gibt es keinen belastbaren Hinweis auf denselben Mechanismus. Diese Tests bleiben separate Untersuchungsfälle.

### Nächste technische Prüfungen

- Die Face-Network-Programme und ihre Ressourcenbindungen identifizieren: Raw SRV/UAV, StructuredBuffer oder TypedBuffer; tatsächliche Descriptor-Basis, Stride, Index und Byteoffset feststellen.
- Shader-/DXIL-/SPIR-V-Dumps auf `VK_NV_raw_access_chains`, `OpRawAccessChainNV`, Robustness-Modi und 32-Bit-Zwischenarithmetik untersuchen.
- Den synthetischen Fall aus PR #542 auf der konkreten NVIDIA-Konfiguration reproduzieren oder dessen Test-/Fix-Implementierung mit dem in diesem Fork verwendeten Shader-Emitter vergleichen.
- Wenn die Face-Network-Offsets nachweislich weit unter den problematischen Grenzen bleiben, die 32-Bit-Wraparound-Hypothese für diesen Fehler zurückstufen.
- Für die Unit-Tests keine Änderungen ableiten, solange ihre jeweiligen Fehlerursachen nicht separat belegt sind.

**Status:** Hypothese dokumentiert; gleicher Treiber und ein reproduzierter verwandter Raw-Buffer-Fehler gefunden. Ein kausaler Zusammenhang mit den deformierten Lippen ist noch nicht nachgewiesen. Ein Zusammenhang mit den bisher roten Unit-Tests ist nach der Prüfung ihrer Fehlerpunkte derzeit unwahrscheinlich.


## Descriptor-Cluster: Einordnung der vier Upstream-Fehler (2026-12-05)

Die vier fehlgeschlagenen Host-Tests aus dem unveränderten NVIDIA-Upstream-Baseline-Lauf wurden erneut direkt mit dem Quellcode abgeglichen. Die drei Alignment-Tests und der Queue-Test scheitern aus zwei voneinander unabhängigen Gründen:

### 1. Drei Tests haben alte 16-Byte-Erwartungen

Betroffen:
- `descriptor::host::tests::a_structured_view_made_raw_passes_the_host_check`
- `descriptor::host::tests::raw_twins_show_the_views_bytes`
- `descriptor::host::tests::views_off_their_elements_are_told`

Der Produktionscode definiert in `descriptor/host.rs` `RAW_ALIGN: u64 = 4`. Die Tests im NVIDIA-Upstream erwarten dagegen an mehreren Stellen noch 16-Byte-Ausrichtung:
- `raw_window(4, ...)` soll `None` liefern.
- `twin_window` soll auf eine 16-Byte-Grenze abrunden.
- `off_elements(8, 0, true, ...)` soll wegen der 16-Byte-Grenze `true` liefern.

Mit `RAW_ALIGN = 4` sind diese Erwartungen rechnerisch falsch. Das erklärt die Assertion-Fehler, aber entscheidet noch nicht, ob die 4-Byte-Policy auf dem NVIDIA-Layer fachlich korrekt ist. Auffällig ist, dass Kommentare in derselben Datei weiterhin sagen, Raw-Views müssten auf 16 Bytes beginnen, während die Konstante 4 beträgt. Dieser Widerspruch muss als eigener Code-/Dokumentationspunkt offenbleiben, bis die tatsächliche vkd3d-proton- und NVIDIA-Layer-Semantik geklärt ist.

### 2. Der Queue-Test erwartet ein Verhalten, das die Implementierung ausdrücklich nicht mehr hat

Betroffen:
- `descriptor::host::tests::slots_held_for_lack_of_room_come_back_when_there_is_room`

Der Test erwartet, dass gehaltene Slots bei Frame 101 allein durch Zeitablauf wieder in `due` auftauchen. Die Implementierung setzt beim `hold` jedoch `due = u64::MAX`; sie beschreibt ausdrücklich, dass der Slot erst nach erneut gemeldetem Speicherplatz (`room`), Wake oder einem neuen Write wieder ausgegeben wird. Das ist Absicht: Auf einer vollen GPU sollen dieselben nicht ausführbaren Slots nicht bei jedem Durchlauf erneut die Queue blockieren.

### 3. Historischer Beleg: Parent PR #191

[PR #191](https://github.com/lobomfz/VIctory-xmem/pull/191) hat genau diese Test-Erwartungen aktualisiert, ohne Produktionscode zu ändern:
- 16-Byte-Erwartungen durch Dword-/4-Byte-Erwartungen ersetzt und einen nicht-4-Byte-ausgerichteten Fall ergänzt.
- Zeitablauf als Freigabe der gehaltenen Slots entfernt; explizite Wake-/Room-/Rewrite-Semantik getestet.
- Der PR berichtet 26 Pass / 5 Fail vor und 32 Pass / 0 Fail nach der Testkorrektur auf RX 7900 XT, Wine 11.22 und dem Fork-vkd3d-proton.
- Windows und andere Treiber waren ausdrücklich nicht getestet.

Der NVIDIA-Fork hat diese Testaktualisierung nicht übernommen, obwohl er die zugehörigen Produktionsannahmen enthält. Daher laufen hier veraltete Test-Erwartungen gegen neuere Implementierungssemantik.

### 4. Was daraus folgt – und was nicht

- Die drei Alignment-Fehler sind keine Evidenz für den 620.73-Fehler bei 32-Bit-Offset-Arithmetik. Die Testwerte liegen im kleinen Bereich; geprüft werden Alignment und Fensterberechnung.
- Der Queue-Fehler ist ein reiner CPU-seitiger Zustands-/Scheduling-Test und hat keinen Bezug zur Raw-Buffer-Arithmetik.
- PR #191 liefert eine plausible, konkret begründete Testkorrektur, aber keinen NVIDIA-spezifischen Validierungsnachweis.
- Die 4-Byte-Policy wird deshalb nicht blind zurück auf 16 gesetzt. Zuerst muss die Diskrepanz zwischen `RAW_ALIGN = 4`, den 16-Byte-Kommentaren, dem D3D12-Raw-View-Vertrag und dem tatsächlich verwendeten Wine/vkd3d-proton/NVIDIA-Layer-Pfad aufgelöst werden.

### 5. Nächster Punkt im Descriptor-Cluster

Der vierte Upstream-Fehler `descriptor::tests::views_die_with_their_resource` ist separat: Der ursprüngliche Test verwendet einen künstlichen, ungültigen COM-Resource-Pointer. Unter Windows führt der Recording-Pfad zur Dereferenzierung und Access Violation. Der bereits genehmigte Feature-Branch-Fix ersetzt diesen Pointer durch ein echtes Test-Resource-Objekt; der isolierte Test bestand danach. Das ist ein Test-Fixture-Fehler, nicht Raw-Alignment.

Damit sind die vier Descriptor-Fehler aus dem Upstream-Baseline-Log klassifiziert: drei veraltete Alignment-Erwartungen, ein veralteter Queue-Zeitablauf-Test. Der Prozessabsturz im Resource-Lifetime-Test ist ein fünfter, separater Fixture-Fehler. Es ist noch keine Aussage darüber getroffen, ob die NVIDIA-Laufzeit selbst alle betreffenden Pfade korrekt ausführt.


## Nächster Fehlercluster: die beiden Indirect-Tests (2026-12-05)

Betroffen:
- `indirect::tests::host_list_reuses_and_grows_scratch_across_submissions` (`indirect.rs:2809`)
- `indirect::tests::host_list_window_executions_need_no_barrier_of_their_own` (`indirect.rs:3231`)

### Beobachteter Fehler

Beide Tests erhalten von `HostList::indirect_state(...)` den Wert `D3D12_RESOURCE_STATE_COMMON (0)`, erwarten aber `D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT (512)`.

### Ursache im Produktionscode

`indirect::around()` wählt zwischen zwei Synchronisationsmodellen:
- Wenn `list.list.precise()` einen Enhanced-Barrier-Command-List-Zugriff liefert, wird `Around::Named` verwendet. Der Clamp zeichnet benannte Enhanced Barriers auf. In diesem Pfad ruft `clamp_into()` absichtlich **nicht** `list.indirect_readable(dst)` auf.
- Andernfalls wird `Around::States` verwendet. Der Code zeichnet klassische Resource-State-Transitions auf und markiert danach den Scratch-Buffer als `INDIRECT_ARGUMENT`.

`HostList::indirect_state()` ist ausdrücklich nur der klassische Software-State-Tracker: Er gibt `INDIRECT_ARGUMENT` zurück, wenn `indirect_readable` für genau diesen Buffer gesetzt wurde, sonst `COMMON`. Im Enhanced-Barrier-Pfad bleibt er daher erwartungsgemäß bei `COMMON`; die Synchronisation wird über benannte Barriers beschrieben und nicht über diesen Legacy-State-Tracker.

### Was die CI-Ausgabe beweist

Die beiden Assertions schlagen mit `COMMON` statt `INDIRECT_ARGUMENT` fehl. Da `bound()`/ `bound_ahead()` erfolgreich einen Scratch-Buffer zurückgeben und der Tracker nur im klassischen `Around::States`-Pfad auf `INDIRECT_ARGUMENT` gesetzt wird, ist das ein starker direkter Hinweis, dass die Windows-CI den Enhanced-Barrier-Pfad ausgeführt hat. Die Logs geben den Feature-Support nicht separat aus; die Schlussfolgerung folgt aus der Verzweigung und dem beobachteten Tracker-Wert.

Die Assertion prüft somit nicht die tatsächliche GPU-Synchronisation, sondern nimmt fälschlich an, dass immer der klassische State-Tracking-Pfad aktiv ist. Die Tests müssen den gewählten Synchronisationsmodus berücksichtigen. Ihre späteren GPU-Ausführungs- und Ergebnisprüfungen bleiben wichtig und dürfen nicht entfernt werden.

### Vorläufige Klassifikation

**Testannahme nicht portabel über beide Barrier-Modelle hinweg.** Der Fehler ist derzeit kein Beleg für einen fehlenden Barrier, einen fehlerhaften Scratch-Buffer oder einen NVIDIA-Raw-Offset-Bug. Die passende Testkorrektur sollte den erwarteten Tracker-Wert vom tatsächlich verwendeten Modus abhängig machen und weiterhin die Ausführungsergebnisse sowie Debug-Layer-Meldungen prüfen.

### Noch offen

- Prüfen, wie der Test unter Wine/vkd3d-proton/NVIDIA den Enhanced-Barrier-Support meldet und welchen Pfad er dort tatsächlich nimmt.
- Einen kleinen gezielten Test ergänzen oder die bestehende Testassertion so formulieren, dass beide Modi korrekt geprüft werden.
- Keine Änderung am Feature-Branch vornehmen, bis die erwartete Testsemantik und der Runtime-Pfad bestätigt sind.


## Korrektur: Jobs-Panik-Test ist im Diagnose-CI-Lauf erfolgreich

Die zuvor als fehlgeschlagen notierte `jobs::tests::a_panicking_job_reaches_the_caller`-Meldung war eine Fehlinterpretation des Logs. Der Test löst absichtlich Panics in Jobs aus; der Rust-Panic-Hook schreibt diese auch dann ins Log, wenn sie korrekt per `catch_unwind` abgefangen werden. Der Lauf endet ausdrücklich mit:

`test jobs::tests::a_panicking_job_reaches_the_caller ... ok`

Der Test gehört daher **nicht** zur tatsächlichen Fehlerliste dieses CI-Laufs. Die Panikmeldungen sind erwartetes Testverhalten. Frühere Notizen, die ihn als fehlgeschlagen aufführen, sind hiermit korrigiert.


## Pipeline-Tests: Cache-Writer wird im Test nicht eingerichtet (2026-12-05)

Betroffen:
- `pipeline::host::tests::a_mesh_pipeline_loads_from_the_library` (`pipeline/host.rs:1410`)
- `pipeline::host::tests::depth_bounds_pipeline_loads_and_filters_draws` (`pipeline/host.rs:1550`)

Beide Tests:
1. Erzeugen eine Pipeline mit einem Namen.
2. Lesen den Zähler `library::LOADED`.
3. Erzeugen dieselbe Pipeline erneut.
4. Erwarten, dass `LOADED` gestiegen ist, also die zweite Erstellung aus der Pipeline-Library geladen wurde.

Der Produktionspfad speichert neu erzeugte Pipelines jedoch nicht synchron. `library::pipeline()` schickt `Write::Store` an den Hintergrund-Writer. Dieser Writer wird in `writer()` nur angelegt, wenn `DIR.get()` gesetzt ist. `DIR` wird ausschließlich über `use_pipeline_cache(dir)` gesetzt. Ohne gesetztes Verzeichnis liefert `writer()` sofort `None`; dann wird die erzeugte Pipeline nicht in die Library geschrieben. Der nächste Aufruf kann sie folglich nicht laden und `LOADED` bleibt unverändert.

Die beiden Tests rufen in ihrem Setup kein `use_pipeline_cache(dir)` auf und stellen auch kein temporäres Cache-Verzeichnis bereit. Sie testen damit einen Load-Pfad, ohne den zugehörigen Store-Pfad zu aktivieren. Das erklärt die beiden fehlgeschlagenen `LOADED > loaded`-Assertions.

### Klassifikation

**Test-Fixture-/Setup-Fehler, sehr wahrscheinlich deterministisch**, sofern nicht ein anderer Test zuvor global `use_pipeline_cache` gesetzt hat. Die Pipeline-Erzeugung selbst gelingt (beide `.expect(...)`-Aufrufe passieren); fehlgeschlagen ist allein die Annahme, dass die zweite Erzeugung aus einer persistenten/intern gespeicherten Library geladen werden muss.

### Geeignete Korrektur – noch nicht umgesetzt

- Für diese Tests ein dediziertes temporäres Pipeline-Cache-Verzeichnis vor dem ersten Zugriff auf `library()` einrichten und sicherstellen, dass der asynchrone Store abgeschlossen ist, bevor der zweite Load erwartet wird; oder
- den Load-/Store-Mechanismus isoliert mit einer explizit initialisierten Test-Library testen.

Da `DIR` und `LIBRARY` globale `OnceLock`s sind, muss das Test-Setup die Initialisierungsreihenfolge und Parallelität berücksichtigen. Ein bloßes kurzes Sleep wäre keine robuste Lösung.

Das ist kein nachgewiesener Shader-, Mesh-Shader-, Depth-Bounds- oder NVIDIA-Treiberfehler.


## Resource-Test: Assertion vor Abschluss der asynchronen Thin-List-Übersetzung (2026-12-05)

Betroffen:
- `resource::tests::buffer_data_reaches_the_host_texture` (`resource.rs:4512`)

### Was der Test erwartet

Der Test erstellt eine Title-Texture und einen Title-Buffer, zeichnet einen `CopyTextureRegion`-Upload auf, reicht die Command List über die Queue ein und erwartet danach, dass die Host-Texture-Kopie von mehr als zwei `Arc`-Referenzen gehalten wird. Eine davon soll laut Kommentar aus der Upload-List stammen und die Texture bis zum Reset am Leben halten.

### Tatsächlicher Pfad

- `list::new_list()` prüft unter Windows `thin::on()`.
- `thin::on()` liefert `true`, sobald ein Host-GPU-Gerät existiert; die Title-List wird daher zunächst nur als Stream aufgezeichnet und hat selbst keine direkte `HostList`.
- `queue::execute()` reicht diese Recording über `queue::behind::submit()` asynchron an die Übersetzungs-/Submission-Lane weiter und kehrt zurück.
- Erst der Hintergrundpfad übersetzt den Stream auf eine eigene Host-List. Dort führt `copy_texture_region()` schließlich `ensure_state()` aus; `HostList::transition()` legt dabei die `Arc`-Referenz in der State-Map der Host-List ab.
- Der Test fragt den `Arc`-Zähler unmittelbar nach `queue::execute()` ab und ruft davor weder `queue::behind::drain()` noch eine andere sichtbare Synchronisation mit der Übersetzung auf.

### Vorläufige Erklärung

Die Assertion kann vor der Übersetzung des eingereichten Streams laufen. Dann hält die Host-List die Texture noch nicht, und `host_copy(image)` sieht nur die Referenz des Title-Resources plus die temporäre Referenz des Aufrufs: `strong_count == 2`. Das passt exakt zum beobachteten Fehler `strong_count > 2`.

Das ist eine **Test-Synchronisationslücke/Race**, kein bisher belegter Fehler beim Texture-Upload oder VRAM-Room-Management. Die Änderung der `room()`-Policy erklärt den Fehler nicht: Der Diagnose-Lauf mit wiederhergestellter Upstream-Room-Logik scheiterte an derselben Assertion.

### Noch zu verifizieren

- Vor der Arc-Assertion die Submission-Lane explizit drainen/warten und prüfen, ob der Test dann besteht.
- Alternativ den Test so strukturieren, dass er auf die konkrete Übersetzung/Submission wartet, statt auf eine zeitlich angenommene Hintergrundaktion.
- Danach weiterhin den tatsächlichen Readback-Inhalt prüfen; die Arc-Assertion allein beweist keine korrekten Upload-Bytes.

Noch keine Produktionscodeänderung abgeleitet.


## Watch-Test: Windows Write-Watch-Abfrage liefert `None` (2026-12-05)

Betroffen:
- `watch::tests::the_rest_of_the_one_asking_has_a_number_of_its_own` (`watch.rs:3591`)

### Fehlerpunkt

Der Test scheitert nicht an der abschließenden Reihenfolge der Asking-Nummern, sondern bereits bei:

`writes(p, p + 4 * PAGE, false).expect("watched")`

`writes()` liefert also `None`, obwohl der Testspeicher mit `VirtualAlloc(MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE)` angelegt wurde.

### Tatsächlicher Pfad

- Der Test übergibt genau eine Range an `ask_ahead()`. Diese Funktion kehrt bei weniger als zwei Ranges sofort zurück; sie fragt den Kernel in diesem Fall also noch nicht ab.
- `writes(..., false)` geht danach in `kernel_written()`.
- `kernel_written()` liefert `None`, wenn `um::blind()` den Bereich als bereits gezeigten Speicher markiert oder wenn der Windows-Aufruf `GetWriteWatch(WRITE_WATCH_FLAG_RESET, ...)` fehlschlägt.
- Die Testallokation ist eine frische gewöhnliche `MEM_WRITE_WATCH`-Reservation und sollte nicht als vom UM-Layer gezeigter Bereich markiert sein. Der naheliegende verbleibende Grund ist daher ein fehlgeschlagener `GetWriteWatch`-Aufruf.

### Status

**Noch nicht abschließend erklärt.** Der CI-Log enthält nur das fehlgeschlagene `Option::expect`, aber weder `GetLastError()` noch den konkreten Rückgabecode von `GetWriteWatch`. Ohne diesen Fehlercode wäre jede Aussage über einen Windows-Runner-Bug, API-Missbrauch oder eine Interaktion mit dem UM-Layer Spekulation.

### Nächster Diagnose-Schritt

Einen gezielten Test-/Diagnosepfad ergänzen, der unmittelbar nach fehlgeschlagenem `GetWriteWatch` den Win32-Fehlercode, Startadresse, Länge, angeforderte Seitenanzahl und die zurückgegebene Granularität protokolliert. Zusätzlich die API auf einer frischen minimalen `MEM_WRITE_WATCH`-Allokation isoliert testen. Erst damit lässt sich entscheiden, ob die Runtime-Abfrage falsch ist oder die CI-Umgebung den Testvertrag nicht erfüllt.

Das ist CPU-/Windows-VM-Speicherverhalten und kein GPU- oder NVIDIA-Shader-Test.
