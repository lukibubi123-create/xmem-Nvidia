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
- Am 2. Dezember änderte Parent-Commit [`06589c54`](https://github.com/lobomfz/VIctory-xmem/commit/06589c54e3c881397db6e6c310515e803f97a9c4) die Tests auf Dword-/4-Byte-Verhalten. Der Patch änderte die Testfälle und Kommentare, nicht die Alignment-Implementierung.

Beispiele aus diesem Test-Update:

- `raw_window(4, ...)`: von erwartetem `None` auf `Some((1, 500))`.
- `twin_window`: die erwarteten Startpositionen wurden von 16-Byte-Grenzen auf Dword-Grenzen verschoben.
- `off_elements`: mehrere 16-Byte-Erwartungen wurden durch Dword-Erwartungen ersetzt.

Damit ist die frühere Erklärung „der NVIDIA-Fork hat die Tests geändert, aber den Code nicht nachgezogen“ zu grob: Die NVIDIA-Tests sind älter; das Parent-Repository hat sie später an den 4-Byte-Code angepasst. **Ob diese spätere Testanpassung technisch richtig war, ist aber eine andere Frage.**

#### Technischer Gegencheck: D3D12 verlangt 16 Byte für Raw-Views

Microsofts DirectX-Spezifikation dokumentiert ausdrücklich:

- Bei `D3D12_BUFFER_SRV_FLAG_RAW` muss der Offset 16-Byte-ausgerichtet sein.
- Die relevante Konstante ist `D3D12_RAW_UAV_SRV_BYTE_ALIGNMENT`.
- Die D3D12-Unterlagen führen für Raw SRV/UAV ebenfalls einen 16-Byte-Floor auf.

Quellen:
- [Microsoft DirectX: Revised Create Views – Runtime validation](https://microsoft.github.io/DirectX-Specs/d3d/D3D12RevisedCreateViews.html)
- [Microsoft DirectX: Tight Placed Resource Alignment](https://microsoft.github.io/DirectX-Specs/d3d/D3D12TightPlacedResourceAlignment.html)
- [Microsoft Learn: D3D12_BUFFER_SRV](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/ns-d3d12-d3d12_buffer_srv)

Das ist nicht nur eine theoretische Randbedingung: Im NVIDIA-Fork steht im Kommentar von `buffer_view_ok`, dass Raw-Views bei 16 Byte beginnen müssen. Auch `twin_window`, `move_raw` und mehrere Kommentare beschreiben diese 16-Byte-Grenze. Der Code verwendet aber `RAW_ALIGN = 4`:

- `raw_window` akzeptiert damit Startoffsets, die nur auf 4 Byte ausgerichtet sind.
- `buffer_view_ok` prüft `first * 4` gegen 4 statt 16.
- `twin_window` richtet die Raw-Kopie auf 4 statt 16 Byte aus.
- `off_elements` verwendet dieselbe 4-Byte-Grenze.

Ein Raw-SRV mit `FirstElement = 1` entspricht einem Byteoffset von 4. Das ist nach dem dokumentierten D3D12-Raw-View-Vertrag nicht 16-Byte-ausgerichtet. Die Parent-Teständerung, die genau diesen Fall akzeptiert, ist deshalb **kein ausreichender Beleg für gültiges D3D12-Verhalten**. Dass die frühere Implementierung 4 Byte ausdrücklich an den aktiven Unified-Memory-Pfad band, ist ein Hinweis auf eine beabsichtigte Sonderbehandlung – aber noch keine Erklärung, wie diese mit der D3D12-API-Anforderung vereinbar sein soll.

**Aktueller Zwischenstand:** Die drei fehlschlagenden NVIDIA-Tests decken mit hoher Wahrscheinlichkeit eine echte Implementierungslücke auf: Die 16-Byte-Tests passen zum dokumentierten D3D12-Vertrag und zum Kommentar im Code, während die Implementierung 4 Byte akzeptiert und solche Raw-Descriptors tatsächlich an D3D12 weitergibt. Der Parent hat die Tests später auf 4 Byte gelockert, ohne die Alignment-Implementierung zu ändern; diese Lockerung scheint dem dokumentierten D3D12-Raw-View-Vertrag zu widersprechen. Die 16-Byte-Anforderung bleibt daher vorläufig die technisch besser belegte Erwartung. Noch offen ist, warum die ältere Implementierung 4 Byte bei aktivem Unified Memory verwendete und ob das ein AMD-spezifischer Sonderpfad oder bereits ein Fehler war.

Noch zu prüfen: ob alle betroffenen Pfade tatsächlich D3D12-Raw-SRV/UAV-Deskriptoren erzeugen, wie die Unified-Memory-Sonderbehandlung gedacht war und ob ein anderer Offset-/Copy-Schritt die API-Anforderung erfüllt. Erst danach entscheiden wir über `RAW_ALIGN` und die Tests.

### B. TextureQueue-Test: Zeit allein gibt gehaltene Slots nicht frei

Fehlgeschlagener Test: `slots_held_for_lack_of_room_come_back_when_there_is_room`.

Der NVIDIA-Fork erwartete, dass Slots bei Frame 101 wieder fällig werden. Der Produktionscode setzt in `hold()` jedoch `due = u64::MAX`; die Freigabe erfolgt über `room()` oder `wake()`, nicht durch bloßen Zeitablauf.

Parent-Commit [`06589c54`](https://github.com/lobomfz/VIctory-xmem/commit/06589c54e3c881397db6e6c310515e803f97a9c4) änderte den Test ausdrücklich auf „Time alone does not release held slots“ und prüft danach, dass `due(101)` weiterhin dieselben nicht gehaltenen Slots liefert wie `due(2)`.

**Zwischenfazit:** Hier passt die aktualisierte Parent-Test-Erwartung zur dokumentierten Queue-Implementierung. Der alte NVIDIA-Test scheint eine überholte Annahme über das Wake-Verhalten zu enthalten. Dies ist ein anderer Fall als die Raw-Alignment-Frage.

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
