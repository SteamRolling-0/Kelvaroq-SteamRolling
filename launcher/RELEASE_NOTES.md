# Kelvaroq 0.3.1-test.46

## Français

Passer de la test.45 à la test.46

Correctifs
- Affichages larges de 2160 lignes (5120×2160) : DLAA et les échelles de rendu personnalisées élevées sont disponibles, sans casser l’image.
- Cartes AMD : un réglage de shader coûteux, actif depuis la test.42, est coupé.
- Cartes AMD : moins de pertes de la carte graphique juste après l’entrée dans le monde.
- Longues sessions : la mémoire vidéo libérée par les textures est rendue, au lieu de rester inutilisée.
- Clavier et souris : la souris capturée coûte moins au jeu, même à haute fréquence d’interrogation.
- Plantages : leur résumé signale maintenant des fichiers du jeu abîmés ou incomplets, à recopier.
- Relancer depuis le menu du jeu relance bien le jeu, au lieu de signaler un plantage.
- Chute rare de la cadence avec XeSS et la génération d’images coupée : corrigée.
- Les réglages de sûreté de la test.45 sont maintenant dans le moteur, pour toutes les cartes et les bancs d’essai lancés par un assistant.
- Les diagnostics carte ne se rallument que pour une session, après une carte perdue.
- La génération d’images automatique est coupée par défaut, au choix du joueur.

Nouveautés
- Limite d’images au choix : images affichées ou rendues.
- Effets graphiques réglables en direct.
- Filtrage anisotrope au choix.
- Netteté CAS au choix, à côté de NIS avec DLSS.
- Mesure « 1 pour cent bas » dans le panneau.
- Curseur masqué automatiquement, focus rendu au jeu.
- Bouton Relancer.
- Préparation des shaders plus discrète.
- Latence réduite selon la marque de la carte : Anti-Lag 2 pour AMD, Xe Low Latency pour Intel.
- Génération d’images DLSS ×3 et ×4 non officielle proposée dès la première partie sur RTX 20 et 30.

Améliorations
- Cartes Intel Arc (B580 et Alchemist) : diagnostics, attente d’exposition et atomiques améliorés.
- Cartes de 8 Go : le budget de textures ne baisse qu’après un vrai dépassement.
- Optimisations du moteur : processeur, carte graphique, stockage, ray tracing, DLSS et XeSS.
- La test.46 garde la clé commune du cache de shaders. Les cartes Intel et AMD (Radeon) refont une Préparation des shaders, une seule fois. NVIDIA ne prépare rien de nouveau.

## English

Updating from test.45 to test.46

Fixes
- 5120×2160 displays: DLAA and high custom render scales are available, without breaking the image.
- AMD cards: a costly shader setting, active since test.42, is turned off.
- AMD cards: fewer graphics card losses right after entering the world.
- Long sessions: video memory freed by textures is given back instead of staying unused.
- Keyboard and mouse: the captured mouse costs the game less, even at high polling rates.
- Crashes: their summary now points out damaged or incomplete game files, to be copied again.
- Restart from the in-game menu now restarts the game instead of reporting a crash.
- Rare frame-rate drop with XeSS and frame generation off: fixed.
- The safety settings of test.45 are now built into the engine, for all cards and assistant-run benchmarks.
- Card diagnostics only turn back on for one session, after a lost card.
- Automatic frame generation is off by default, at the player's choice.

New features
- Frame limit of your choice: displayed or rendered frames.
- Graphics effects adjustable live.
- Anisotropic filtering of your choice.
- CAS sharpening of your choice, next to NIS with DLSS.
- "1 percent low" reading in the panel.
- Cursor hidden automatically, focus given back to the game.
- Restart button.
- Quieter shader preparation.
- Reduced latency by card brand: Anti-Lag 2 for AMD, Xe Low Latency for Intel.
- Unofficial DLSS ×3 and ×4 frame generation offered from the first session on RTX 20 and 30.

Improvements
- Intel Arc cards (B580 and Alchemist): better diagnostics, exposure wait and atomics.
- 8 GB cards: the texture budget only drops after a real overrun.
- Engine optimizations: CPU, GPU, storage, ray tracing, DLSS and XeSS.
- test.46 keeps the common shader cache key. Intel and AMD (Radeon) cards redo Shader Preparation once. NVIDIA prepares nothing new.

## Deutsch

Von test.45 auf test.46 aktualisieren

Fehlerbehebungen
- Breite Displays mit 2160 Zeilen (5120×2160): DLAA und hohe benutzerdefinierte Render-Skalierungen sind verfügbar, ohne das Bild zu stören.
- AMD-Grafikkarten: Eine teure Shader-Einstellung, aktiv seit test.42, ist abgeschaltet.
- AMD-Grafikkarten: weniger verlorene Grafikkarten direkt nach dem Betreten der Welt.
- Lange Sitzungen: Von Texturen freigegebener Videospeicher wird zurückgegeben, statt ungenutzt zu bleiben.
- Tastatur und Maus: Die erfasste Maus kostet das Spiel weniger, auch bei hohen Abfrageraten.
- Abstürze: Ihre Zusammenfassung weist jetzt auf beschädigte oder unvollständige Spieldateien hin, die neu kopiert werden sollten.
- Neustart aus dem Spielmenü startet das Spiel jetzt wieder, statt einen Absturz zu melden.
- Seltener Einbruch der Bildrate mit XeSS und abgeschalteter Bildgenerierung: behoben.
- Die Sicherheitseinstellungen von test.45 sind jetzt in der Engine, für alle Grafikkarten und von einem Assistenten gestartete Benchmarks.
- Karten-Diagnosen schalten sich nur noch für eine Sitzung wieder ein, nach einer verlorenen Karte.
- Die automatische Bildgenerierung ist standardmäßig aus, nach Wahl des Spielers.

Neu
- Bildlimit nach Wahl: angezeigte oder gerenderte Bilder.
- Grafikeffekte live einstellbar.
- Anisotrope Filterung nach Wahl.
- CAS-Schärfe nach Wahl, neben NIS mit DLSS.
- Anzeige „1 Prozent niedrigste“ im Panel.
- Mauszeiger wird automatisch ausgeblendet, der Fokus geht ans Spiel zurück.
- Schaltfläche Neustart.
- Dezentere Shader-Vorbereitung.
- Geringere Latenz je nach Marke der Grafikkarte: Anti-Lag 2 für AMD, Xe Low Latency für Intel.
- Inoffizielle DLSS-Bildgenerierung ×3 und ×4 ab der ersten Sitzung auf RTX 20 und 30.

Verbesserungen
- Intel-Arc-Karten (B580 und Alchemist): bessere Diagnosen, Belichtungswartezeit und Atomics.
- Karten mit 8 GB: Das Textur-Budget sinkt erst nach einer echten Überschreitung.
- Engine-Optimierungen: Prozessor, Grafikkarte, Speicher, Raytracing, DLSS und XeSS.
- test.46 behält den gemeinsamen Schlüssel des Shader-Caches. Intel- und AMD-Karten (Radeon) führen die Shader-Vorbereitung einmalig erneut durch. NVIDIA bereitet nichts neu vor.

## Español

Actualizar de test.45 a test.46

Correcciones
- Pantallas anchas de 2160 líneas (5120×2160): DLAA y las escalas de renderizado personalizadas altas están disponibles, sin romper la imagen.
- Tarjetas AMD: un ajuste de shader costoso, activo desde la test.42, queda desactivado.
- Tarjetas AMD: menos pérdidas de la tarjeta gráfica justo después de entrar en el mundo.
- Sesiones largas: la memoria de vídeo liberada por las texturas se devuelve en lugar de quedar sin usar.
- Teclado y ratón: el ratón capturado cuesta menos al juego, incluso con frecuencias de sondeo altas.
- Fallos: su resumen ahora indica archivos del juego dañados o incompletos, que conviene volver a copiar.
- Reiniciar desde el menú del juego ahora vuelve a iniciar el juego en lugar de informar de un fallo.
- Caída rara de la tasa de fotogramas con XeSS y la generación de fotogramas desactivada: corregida.
- Los ajustes de seguridad de la test.45 ahora están en el motor, para todas las tarjetas y las pruebas de rendimiento lanzadas por un asistente.
- Los diagnósticos de la tarjeta solo se reactivan durante una sesión, tras perder la tarjeta.
- La generación de fotogramas automática está desactivada por defecto, a elección del jugador.

Novedades
- Límite de fotogramas a elegir: fotogramas mostrados o renderizados.
- Efectos gráficos ajustables en directo.
- Filtrado anisotrópico a elegir.
- Nitidez CAS a elegir, junto a NIS con DLSS.
- Medida « 1 por ciento bajo » en el panel.
- Cursor oculto automáticamente, foco devuelto al juego.
- Botón Reiniciar.
- Preparación de shaders más discreta.
- Latencia reducida según la marca de la tarjeta: Anti-Lag 2 para AMD, Xe Low Latency para Intel.
- Generación de fotogramas DLSS ×3 y ×4 no oficial desde la primera partida en RTX 20 y 30.

Mejoras
- Tarjetas Intel Arc (B580 y Alchemist): mejores diagnósticos, espera de exposición y atómicas.
- Tarjetas de 8 GB: el presupuesto de texturas solo baja tras un exceso real.
- Optimizaciones del motor: procesador, tarjeta gráfica, almacenamiento, ray tracing, DLSS y XeSS.
- La test.46 conserva la clave común de la caché de shaders. Las tarjetas Intel y AMD (Radeon) vuelven a hacer la Preparación de shaders, una sola vez. NVIDIA no prepara nada de nuevo.

## Italiano

Passaggio dalla test.45 alla test.46

Correzioni
- Schermi larghi da 2160 righe (5120×2160): DLAA e le scale di rendering personalizzate elevate sono disponibili, senza rovinare l’immagine.
- Schede AMD: un’impostazione di shader costosa, attiva dalla test.42, è disattivata.
- Schede AMD: meno schede grafiche perse subito dopo l’ingresso nel mondo.
- Sessioni lunghe: la memoria video liberata dalle texture viene restituita invece di restare inutilizzata.
- Tastiera e mouse: il mouse catturato pesa meno sul gioco, anche con frequenze di polling elevate.
- Arresti anomali: il loro riepilogo ora segnala file di gioco danneggiati o incompleti, da copiare di nuovo.
- Riavvia dal menu di gioco ora riavvia davvero il gioco invece di segnalare un arresto anomalo.
- Rara caduta della frequenza dei fotogrammi con XeSS e generazione dei fotogrammi disattivata: corretta.
- Le impostazioni di sicurezza della test.45 ora sono nel motore, per tutte le schede e i benchmark avviati da un assistente.
- Le diagnostiche della scheda si riattivano solo per una sessione, dopo una scheda persa.
- La generazione automatica dei fotogrammi è disattivata per impostazione predefinita, a scelta del giocatore.

Novità
- Limite di fotogrammi a scelta: fotogrammi mostrati o renderizzati.
- Effetti grafici regolabili in tempo reale.
- Filtro anisotropico a scelta.
- Nitidezza CAS a scelta, accanto a NIS con DLSS.
- Misura « 1 per cento più basso » nel pannello.
- Cursore nascosto automaticamente, focus restituito al gioco.
- Pulsante Riavvia.
- Preparazione degli shader più discreta.
- Latenza ridotta in base alla marca della scheda: Anti-Lag 2 per AMD, Xe Low Latency per Intel.
- Generazione dei fotogrammi DLSS ×3 e ×4 non ufficiale dalla prima partita su RTX 20 e 30.

Miglioramenti
- Schede Intel Arc (B580 e Alchemist): diagnostiche, attesa di esposizione e atomiche migliorate.
- Schede da 8 GB: il budget delle texture cala solo dopo un vero superamento.
- Ottimizzazioni del motore: processore, scheda grafica, archiviazione, ray tracing, DLSS e XeSS.
- La test.46 mantiene la chiave comune della cache degli shader. Le schede Intel e AMD (Radeon) rifanno la Preparazione degli shader, una sola volta. NVIDIA non prepara nulla di nuovo.

## Português do Brasil

Atualização da test.45 para a test.46

Correções
- Telas largas de 2160 linhas (5120×2160): DLAA e as escalas de renderização personalizadas altas estão disponíveis, sem quebrar a imagem.
- Placas AMD: um ajuste de shader custoso, ativo desde a test.42, foi desativado.
- Placas AMD: menos perdas da placa de vídeo logo após entrar no mundo.
- Sessões longas: a memória de vídeo liberada pelas texturas é devolvida em vez de ficar sem uso.
- Teclado e mouse: o mouse capturado pesa menos no jogo, mesmo com taxas de polling altas.
- Falhas: o resumo agora aponta arquivos do jogo danificados ou incompletos, que devem ser copiados novamente.
- Reiniciar pelo menu do jogo agora inicia o jogo novamente em vez de relatar uma falha.
- Queda rara da taxa de quadros com XeSS e a geração de quadros desativada: corrigida.
- Os ajustes de segurança da test.45 agora estão no motor, para todas as placas e os benchmarks iniciados por um assistente.
- Os diagnósticos da placa só voltam a ligar por uma sessão, depois de uma placa perdida.
- A geração de quadros automática vem desativada por padrão, à escolha do jogador.

Novidades
- Limite de quadros à escolha: quadros exibidos ou renderizados.
- Efeitos gráficos ajustáveis ao vivo.
- Filtragem anisotrópica à escolha.
- Nitidez CAS à escolha, ao lado do NIS com DLSS.
- Medida « 1 por cento inferior » no painel.
- Cursor oculto automaticamente, foco devolvido ao jogo.
- Botão Reiniciar.
- Preparação de shaders mais discreta.
- Latência reduzida conforme a marca da placa: Anti-Lag 2 para AMD, Xe Low Latency para Intel.
- Geração de quadros DLSS ×3 e ×4 não oficial desde a primeira partida em RTX 20 e 30.

Melhorias
- Placas Intel Arc (B580 e Alchemist): diagnósticos, espera de exposição e atômicas melhorados.
- Placas de 8 GB: o orçamento de texturas só diminui após um estouro real.
- Otimizações do motor: processador, placa de vídeo, armazenamento, ray tracing, DLSS e XeSS.
- A test.46 mantém a chave comum do cache de shaders. As placas Intel e AMD (Radeon) refazem a Preparação de shaders, uma única vez. A NVIDIA não prepara nada de novo.

## Русский

Переход с test.45 на test.46

Исправления
- Широкие дисплеи с 2160 строками (5120×2160): DLAA и высокие пользовательские масштабы рендеринга доступны, изображение не ломается.
- Видеокарты AMD: затратная настройка шейдеров, действовавшая с test.42, отключена.
- Видеокарты AMD: реже теряется видеокарта сразу после входа в мир.
- Долгие сессии: видеопамять, освобождённая текстурами, возвращается, а не простаивает.
- Клавиатура и мышь: захваченная мышь меньше нагружает игру, даже при высокой частоте опроса.
- Сбои: в сводке о сбое теперь указываются повреждённые или неполные файлы игры, которые нужно скопировать заново.
- Перезапуск из игрового меню теперь снова запускает игру, а не сообщает о сбое.
- Редкое падение частоты кадров с XeSS и отключённой генерацией кадров: исправлено.
- Настройки безопасности из test.45 теперь встроены в движок, для всех видеокарт и тестов, запущенных помощником.
- Диагностика видеокарты включается снова только на одну сессию, после потери карты.
- Автоматическая генерация кадров по умолчанию отключена, по выбору игрока.

Новое
- Ограничение кадров на выбор: показанные или отрисованные кадры.
- Графические эффекты настраиваются на лету.
- Анизотропная фильтрация на выбор.
- Резкость CAS на выбор, рядом с NIS при DLSS.
- Показатель «1 процент минимума» в панели.
- Курсор скрывается автоматически, фокус возвращается игре.
- Кнопка «Перезапустить».
- Более тихая подготовка шейдеров.
- Сниженная задержка в зависимости от марки видеокарты: Anti-Lag 2 для AMD, Xe Low Latency для Intel.
- Неофициальная генерация кадров DLSS ×3 и ×4 с первой игры на RTX 20 и 30.

Улучшения
- Видеокарты Intel Arc (B580 и Alchemist): улучшены диагностика, ожидание экспозиции и атомарные операции.
- Видеокарты с 8 ГБ: бюджет текстур снижается только после реального превышения.
- Оптимизации движка: процессор, видеокарта, хранилище, трассировка лучей, DLSS и XeSS.
- test.46 сохраняет общий ключ кэша шейдеров. Видеокарты Intel и AMD (Radeon) заново выполняют подготовку шейдеров, один раз. NVIDIA ничего нового не готовит.
