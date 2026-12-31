import "@fontsource-variable/inter/opsz.css";
import "./styles/index.css";

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { Start } from "./Start";

const root = document.getElementById("root");
if (!root) throw new Error("В index.html нет элемента #root");

createRoot(root).render(
  <StrictMode>
    <Start />
  </StrictMode>,
);
