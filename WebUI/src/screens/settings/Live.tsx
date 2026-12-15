import { SettingsHead } from "../../components/SettingsLayout";
import { CaptionsSection } from "./Captions";
import { InterpretSection } from "./Interpret";
import { LiveServicesSection } from "./LiveServices";

/** Settings › Ao vivo: what Entrelinhas does during a call (subtitles, interpretation) and the
 *  cloud services they use, keys and costs first, since nothing below runs without them. */
export function LiveSettings({ onBack }: { onBack?: () => void }) {
  return (
    <section className="col set-page">
      <SettingsHead title="Ao vivo" sub="Legendas e interpretação durante as chamadas, e os serviços que elas usam." onBack={onBack} />
      <div className="set-body">
        <LiveServicesSection />
        <CaptionsSection />
        <InterpretSection />
      </div>
    </section>
  );
}
