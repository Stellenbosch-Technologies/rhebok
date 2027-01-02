import { useState } from "react";

const timeNow = () => new Date().toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

export function useLookAgain(look: () => Promise<unknown>, whileLooking: string, whenFound: (time: string) => string = () => "") {
  const [isLooking, setIsLooking] = useState(false);
  const [said, setSaid] = useState("");
  const lookAgain = async (): Promise<boolean> => {
    if (isLooking) return false;
    setIsLooking(true);
    setSaid(whileLooking);
    const isFound = Boolean(await look());
    setSaid(isFound ? whenFound(timeNow()) : `rhebok tried again at ${timeNow()}, and it failed.`);
    setIsLooking(false);
    return isFound;
  };
  return { isLooking, said, lookAgain };
}
