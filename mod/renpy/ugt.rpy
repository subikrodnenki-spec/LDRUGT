# Русский перевод от UGT. Файлы самой игры не изменены.
# Убирается кнопкой «Вернуть оригинал» в программе UGT.

init 999 python in ugt:

    def install():
        import json
        import renpy as engine

        source = engine.loader.load("ugt/ru.json")
        try:
            data = json.loads(source.read().decode("utf-8"))
        finally:
            source.close()
        words = data["text"]
        config = engine.config

        # Реплики и варианты ответа.
        previous = config.say_menu_text_filter

        def translate(text):
            found = words.get(text)
            if found is not None:
                return found
            return previous(text) if previous else text

        config.say_menu_text_filter = translate

        # Надписи интерфейса и имена. Язык None это язык оригинала.
        strings = engine.game.script.translator.strings[None].translations
        for old in words:
            strings[old] = words[old]

        # Шрифты, в которых нет русских букв.
        for font in data["fonts"]:
            for bold in (False, True):
                for italics in (False, True):
                    key = (font, bold, italics)
                    if key not in config.font_replacement_map:
                        config.font_replacement_map[key] = (data["fonts"][font], bold, italics)

    # Без файла с переводом или в незнакомой версии движка игра просто
    # останется на своём языке.
    try:
        install()
    except Exception as error:
        import renpy as engine
        engine.display.log.write("UGT: %r", error)
