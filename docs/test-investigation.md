# Unit-Test Investigation

## Einleitung / Arbeitshypothese

Wir vermuten, dass im NVIDIA-Fork Tests geändert wurden, deren Erwartungen im Produktionscode teilweise nicht erfüllt werden. Diese Vermutung wird hier bewusst als Ausgangshypothese festgehalten – nicht als bereits bewiesene Erklärung. Bei jedem Test müssen wir anhand der Git-Historie und des tatsächlichen API-/Treibervertrags klären, ob der Test veraltet ist, die Implementierung falsch ist oder eine beabsichtigte NVIDIA-Abweichung vorliegt.

## Untersuchungsregeln

Für jeden roten Test dokumentieren wir:

1. **Testabsicht:** Welche Invariante oder welches Verhalten soll geschützt werden?
2. **Historie:** Woher kommen Test und Implementierung? Wann und warum wurden sie geändert?
3. **Technischer Vertrag:** Ist die Erwartung durch D3D12, Vulkan, den Treiber oder das Projekt selbst begründet?
4. **Fehlerursache:** Produktionscode, Test-Fixture, veraltete Erwartung oder CI-/Umgebungsproblem?
5. **Entscheidung:** Code korrigieren, Test korrigieren, Verhalten bewusst ändern oder offenlassen – mit Begründung.

Keine Tests pauschal deaktivieren. Keine Produktionsänderung allein aufgrund eines roten Tests. Die Feature-Branch bleibt während der Untersuchung unverändert, sofern keine konkrete Änderung ausdrücklich freigegeben wird.

## Baseline: Upstream ist nicht grün

Getestet wurde der unveränderte Quellcode des NVIDIA-Upstreams auf Windows GitHub Actions:

- Repository: [CrumbleCode/VIctory-xmem-Nvidia](https://github.com/CrumbleCode/VIctory-xmem-Nvidia)
- getesteter Upstream-Commit: [`fe249f4e1d30180a083fa351176615d5a15868a8`](https://github.com/CrumbleCode/VIctory-xmem-Nvidia/commit/fe249f4e1d30180a083fa351176615d5a15868a8)
- CI-Lauf: [Upstream-Baseline – Windows](https://github.com/lukibubi123-create/xmem-Nvidia/actions/runs/47460027292)
- Testkommando: `cargo test -p victory-gpu --lib -- --test-threads=1 --nocapture)

Der Lauf scheiterte. Vier Tests aus `descriptor::host` meldeten Assertions; anschließend endete der Prozess beim Test `descriptor::tests::views_die_with_their_resource` mit Windows-Status `0xc0000005 (STATUS_ACCESS_VIOLATION)`. Der Prozessabbruch bedeutet, dass dies **keine vollständige Liste aller Upstream-Fehler** ist.

## Descriptor-Cluster

### A. Vier Assertion-Fehler: alte Erwartungen im NVIDIA-Fork

Fehler im Upstream-Baseline-Lauf:

| Test | Fehler / alte Erwartung | Status der Untersuchung |
|---|---|---|
| `a_structured_view_made_raw_passes_the_host_check` | `raw_window(4, 0, 100, 20)` soll `None` liefern | Als veraltete 16-Byte-Erwartung identifiziert |
| `raw_twins_show_the_views_bytes` | Raw-Twin soll teils auf eine 16-Byte-Grenze zurückgehen | Als veraltete 16-Byte-Erwartung identifiziert |
| `views_off_their_elements_are_told` | Offsets wie 8 bzw. 100 sollen wegen 16-Byte-Ausrichtung abgelehnt werden | Als veraltete 16-Byte-Erwartung identifiziert |
| `slots_held_for_lack_of_room_come_back_when_there_is_room` | Gehaltene Slots sollen allein durch Erreichen von Frame 101 wieder fällig werden | Als veraltete Queue-Erwartung identifiziert |

#### Historischer Befund: Die Tests wurden im Parent-Repository aktualisiert

Das NVIDIA-Repository ist laut GitHub-Metadaten ein Fork von [`lobomfz/VIctory-xmem`](https://github.com/lobomfz/VIctory-xmem). Der NVIDIA-Fork wurde am 1. Dezember 2026 initial importiert (Commit [`dd73a0e`](https://github.com/CrumbleCode/VIctory-xmem-Nvidia/commit/dd73a0e4e45a1cf7c98c92e5ead125ff6258af09)).

Im Parent-Repository folgte am 2. Dezember 2026 der Commit [`06589c54`](https://github.com/lobomfz/VIctory-xmem/commit/06589c54e3c881397db6e6c310515e803f97a9c4), Titel: **“tests: cover dword views, descriptor staging and explicit texture wakeups”**.

Dieser Commit änderte in `descriptor/host.rs` die betroffenen Test-Erwartungen ausdrücklich von 16-Byte- auf Dword-/4-Byte-Verhalten:

- `raw_window(4, ...)`: von `None` auf `Some((1, 500))`; zusätzlich wird ein nicht auf 4 Byte ausgerichteter Offset 2 abgelehnt.
- `twin_window`: Erwartungen werden auf Dword-Grenzen geändert; ein Start bei Byte 24 bleibt bei Byte 24 statt auf Byte 16 zurückzugehen.
- `off_elements`: die Beispiele werden auf Dword-Ausrichtung umgestellt.
- `slots_held_for_lack_of_room...`: die Erwartung wird von „bei Frame 101 wieder fällig“ auf „Zeit allein gibt gehaltene Slots nicht frei“ geändert.

Die Produktionskonstante `RAW_ALIGN` ist in beiden verglichenen Quellständen `4`. Die Funktionen `raw_window`, `twin_window` und `off_elements` verwenden diese Konstante. Der Parent-Commit korrigiert hier die Tests/Kommentare; er ändert in diesem Patch nicht die Alignment-Implementierung.

Auch die Queue-Erwartung wurde an das tatsächliche Verhalten angepasst: `hold()` setzt `due = u64::MAX`; die Freigabe erfolgt über `room()` oder `wake()`, nicht durch bloßen Zeitablauf.

**Zwischenfazit:** Die vier Assertion-Fehler sind nach aktuellem Beleg keine fehlende NVIDIA-Code-Anpassung. Der NVIDIA-Fork enthält eine ältere Testfassung, die das Parent-Repository später an das bereits vorhandene Dword-Verhalten angepasst hat. Die erste Arbeitshypothese muss für diese vier Tests daher präzisiert werden: Hier sind die Tests im Fork veraltet, nicht nachweislich der Produktionscode falsch.

#### Technische Frage bleibt offen

Die Git-Historie erklärt, warum die Tests auseinanderlaufen. Sie beweist allein noch nicht, dass Dword-Ausrichtung auf jeder relevanten NVIDIA-/D3D12-Kombination korrekt ist. Vor einer Code- oder Teständerung prüfen wir deshalb noch den API-Vertrag und den konkreten Zweck der Host-Descriptor-Spiegelung. Insbesondere dürfen wir die frühere 16-Byte-Anforderung nicht allein aufgrund alter Kommentare als NVIDIA-Treiberpflicht behandeln.

### B. `views_die_with_their_resource`: Access Violation

Der Test verwendet als angebliche Resource einen künstlichen Pointer:

```rust
let resource = 0x7777_0000usize as This;
create_srv(null, resource, std::ptr::null(), a);
```

Der Windows-Pfad von `record()` ruft `records::describe()` auf. Die Resource-Klassifizierung dereferenziert den übergebenen Pointer über `resource::buffer_bytes()` / `resource()`. Der Test-Pointer zeigt auf kein gültiges Resource-Objekt. Damit kann der Test bereits beim ersten `create_srv` einen Access Violation auslösen – bevor die eigentliche Freigabe-/Generationserwartung geprüft wird.

Der Testkörper ist zwischen NVIDIA-Upstream und Parent-Repository identisch. Das ist ein Test-Fixture-/Testpfad-Problem, nicht automatisch ein NVIDIA-spezifischer Produktionsfehler.

Auf unserer Feature-Branch wurde als gezielte Testkorrektur bereits ein echtes internes Test-Buffer-Objekt statt des künstlichen Pointers verwendet. Der unveränderte Upstream-Baseline-Lauf bestätigt, dass der Fehler auch im Upstream vorhanden ist. Diese Korrektur wurde **nicht** auf die Feature-Branch übertragen oder in den Upstream gemergt.

Offen bleibt, ob `record()`/ `describe()` bei ungültigen oder nicht unterstützten COM-Pointern defensiv sein muss, oder ob der Test schlicht eine gültige Resource-Fixture bereitstellen muss. Das ist anhand der COM-Vertragsgrenzen und der Produktionsaufrufer zu entscheiden.

## Weitere bekannte rote Tests außerhalb des Descriptor-Clusters

Der Feature-Branch-Lauf hatte zusätzlich Fehler in:

- `indirect::tests::host_list_reuses_and_grows_scratch_across_submissions`
- `indirect::tests::host_list_window_executions_need_no_barrier_of_their_own`
- `jobs::tests::a_panicking_job_reaches_the_caller`
- `resource::tests::buffer_data_reaches_the_host_texture`
- `pipeline::host::tests::a_mesh_pipeline_loads_from_the_library`
- `pipeline::host::tests::depth_bounds_pipeline_loads_and_filters_draws`
- `watch::tests::the_rest_of_the_one_asking_has_a_number_of_its_own`

Diese sind **noch nicht** als Upstream-Fehler oder Feature-Regression klassifiziert. Der Upstream-Baseline-Prozess brach im Descriptor-Cluster ab; für diese Tests fehlt daher bislang ein sauberer direkter Upstream-Vergleich.

## Nächste Schritte

1. D3D12-/NVIDIA-Vertrag für Raw Buffer SRV/UAV und die Host-Descriptor-Spiegelung prüfen; keine 16-Byte-Regel ohne belastbare Quelle annehmen.
2. Für `views_die_with_their_resource` COM-Lebenszyklus und Resource-Registrierung nachvollziehen; entscheiden, ob Test-Fixture oder Produktionscode angepasst werden muss.
3. Danach den nächsten Fehlercluster untersuchen. Für jeden Test Parent-Historie, NVIDIA-Fork-Historie, Produktionscode und Upstream-Baseline getrennt festhalten.
4. Bei Bedarf einen aktualisierten vollständigen Upstream-Lauf mit korrigierter Test-Fixture ausführen, ohne die eigentliche Feature-Branch zu verändern.

## Dokumentationsstatus

Diese Datei ist eine laufende technische Untersuchung. Ein Befund gilt erst als abgeschlossen, wenn Historie, technischer Vertrag und reproduzierbares Verhalten zusammenpassen. Änderungen am Produktionscode werden separat und nur nach nachvollziehbarer Begründung vorgenommen.
