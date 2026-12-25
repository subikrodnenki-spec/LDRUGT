import type { Engine } from "./api";

export const ENGINE_NAMES: Record<Engine, string> = {
  unity: "Unity",
  rpg_maker_mv: "RPG Maker MV",
  rpg_maker_mz: "RPG Maker MZ",
  rpg_maker_vx_ace: "RPG Maker VX Ace",
  rpg_maker_vx: "RPG Maker VX",
  rpg_maker_xp: "RPG Maker XP",
  rpg_maker_2000: "RPG Maker 2000/2003",
  ren_py: "Ren'Py",
  game_maker: "GameMaker",
  godot: "Godot",
  unreal: "Unreal Engine",
  unreal_3: "Unreal Engine 3",
  other: "Другой",
  unknown: "Не распознан",
};
