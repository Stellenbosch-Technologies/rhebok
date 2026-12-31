import { useLayoutEffect, useRef, useState } from "react";
import { PageHead } from "./components";
import { ConnectAgents } from "./setup/ConnectAgents";
import { IndexNotes } from "./setup/IndexNotes";
import { PickFolders } from "./setup/PickFolders";
import { Steps, STEPS } from "./setup/Steps";

type Props = { onSkip: () => void; onDone: (query: string) => void; onAgentsChanged: () => void };

export default function Onboarding({ onSkip, onDone, onAgentsChanged }: Props) {
  const [step, setStep] = useState(0);
  const heading = useRef<HTMLHeadingElement>(null);
  const shown = useRef(step);
  const focusHeading = () => heading.current?.focus({ preventScroll: true });
  useLayoutEffect(() => {
    if (shown.current === step) return;
    shown.current = step;
    window.scrollTo(0, 0);
    focusHeading();
  }, [step]);
  return (
    <div className="page setup" data-testid="onboarding">
      <PageHead title="Set up rhebok" aside={<button type="button" className="base-button" onClick={onSkip}>Skip setup</button>}>
        <p>{step < STEPS.length - 1 ? "Nothing is indexed yet. There are three steps, and you can skip each one." : "This is the last step. When the index is ready, rhebok asks a first question for you."}</p>
      </PageHead>
      <Steps step={step} />
      <section className="part setup-step" aria-labelledby="setup-step-title">
        <h2 className="base-part" id="setup-step-title" tabIndex={-1} ref={heading}><span className="unseen">Step {step + 1} of {STEPS.length}: </span>{STEPS[step]}</h2>
        {step === 0 && <PickFolders onNext={() => setStep(1)} onRecovered={focusHeading} />}
        {step === 1 && <ConnectAgents onNext={() => setStep(2)} onRecovered={focusHeading} onAgentsChanged={onAgentsChanged} />}
        {step === 2 && <IndexNotes onDone={onDone} onRestarted={focusHeading} onPickFolders={() => setStep(0)} />}
      </section>
    </div>
  );
}
