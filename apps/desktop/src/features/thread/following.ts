import { createContext, useContext } from "react";

/** Lets go of the end of the page, before something the reader opened further
 *  up would push itself out of sight. */
export const LetGo = createContext<() => void>(() => undefined);
export const useLetGo = () => useContext(LetGo);
