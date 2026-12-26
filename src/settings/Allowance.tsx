import { useState } from "react";

/** Dollars of Actions use a month that GitHub includes in its personal plans. */
const PLANS = [{ name: "Free, $12", dollars: 12 }, { name: "Pro, $18", dollars: 18 }];

/** What the plan includes. GitHub does not say, so it is picked here. */
export function Allowance({ dollars, onChange }: { dollars: number; onChange: (dollars: number) => void }) {
  // Kept apart from the amount, so typing 18 does not jump to Pro.
  const [other, setOther] = useState(!PLANS.some((plan) => plan.dollars === dollars));
  return (
    <section>
      <h2>Actions allowance</h2>
      <div className="card">
        <div className="item" role="radiogroup" aria-label="GitHub plan">
          <span className="what"><b>GitHub plan</b><span>Sets what is included each month. Warns at 80% and 100%.</span></span>
          <span className="seg">
            {PLANS.map((plan) => (
              <label key={plan.name}>
                <input type="radio" name="plan" checked={!other && dollars === plan.dollars} onChange={() => { setOther(false); onChange(plan.dollars); }} />
                {plan.name}
              </label>
            ))}
            <label>
              <input type="radio" name="plan" checked={other} onChange={() => setOther(true)} />
              Other
            </label>
          </span>
        </div>
        {other && (
          <label className="item">
            <span className="what"><b>Dollars a month</b><span>0 turns the warnings off.</span></span>
            <input className="amount" type="number" min={0} aria-label="Dollars a month" value={dollars} onChange={(e) => onChange(Math.max(0, Math.floor(Number(e.target.value) || 0)))} />
          </label>
        )}
      </div>
    </section>
  );
}
