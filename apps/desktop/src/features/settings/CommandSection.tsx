import { useRemoteForms } from "./HostForms";
import { useHostForms } from "./HostForms";
import { useState } from "react";
import {
  type CommandSettings,
  type Exam,
  type Session,
  type Settings,
} from "../../lib/platform";
import { FolderList } from "./FolderList";
import { ReviewerField } from "./ReviewerField";
import { SwitchRow } from "./SwitchRow";
import { useApply } from "./useApply";

interface Props {
  values: Settings;
  onApplied(session: Session): void;
}

export function CommandSection({ values, onApplied }: Props) {
  const { applyCommands } = useHostForms();
  const remote = useRemoteForms();
  const saved = values.commands;
  const [reviewer, setReviewer] = useState(saved.reviewer);
  const { apply, isApplying: isBusy, problem } = useApply(onApplied);

  const change = (next: Partial<CommandSettings>) =>
    apply(() => applyCommands({ ...saved, reviewer: reviewer.trim(), ...next }));

  const saveReviewer = async (name: string) => {
    const next = name.trim();
    setReviewer(next);
    if (next === saved.reviewer) return;
    if (!(await change({ reviewer: next }))) setReviewer(saved.reviewer);
  };

  return (
    <>
      <section className="settings-section" aria-labelledby="commands-heading">
        <h3 className="settings-heading" id="commands-heading">
          執行指令
        </h3>
        <div className="rows">
          <SwitchRow
            name={remote ? "允許在伺服器上執行指令" : "在這台電腦上執行指令"}
            note="每次都說明原因，經你同意並通過審查才執行"
            isOn={saved.enabled}
            isDisabled={isBusy}
            onToggle={() => void change({ enabled: !saved.enabled })}
          />
        </div>
        {problem && (
          <p className="settings-error" role="alert">
            {problem}
          </p>
        )}
      </section>
      <FolderList
        name="從這些資料夾開始"
        note="指令仍有你的帳號權限，可以存取資料夾以外的檔案"
        missing={saved.enabled ? "還沒有資料夾，加入後才能執行指令" : null}
        folders={saved.folders}
        isBusy={isBusy}
        apply={apply}
        onChange={(folders) =>
          applyCommands({ ...saved, reviewer: reviewer.trim(), folders })
        }
      />
      <Reviewer
        values={values}
        reviewer={reviewer}
        setReviewer={setReviewer}
        isBusy={isBusy}
        onSave={(name) => void saveReviewer(name)}
        onExamined={onApplied}
      />
    </>
  );
}

interface ReviewerProps {
  values: Settings;
  reviewer: string;
  setReviewer(name: string): void;
  isBusy: boolean;
  onSave(name: string): void;
  onExamined(session: Session): void;
}

function Reviewer(props: ReviewerProps) {
  const { examineReviewer } = useHostForms();
  const { values, reviewer, setReviewer, isBusy, onSave, onExamined } = props;
  const [isExamining, setExamining] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  if (values.model.kind === "scripted") {
    return (
      <section className="settings-section" aria-labelledby="review-heading">
        <h3 className="settings-heading" id="review-heading">
          審查
        </h3>
        <p className="setting-note">模擬模型無法審查，每個指令都會問你</p>
      </section>
    );
  }
  const examine = async () => {
    setProblem(null);
    setExamining(true);
    try {
      onExamined((await examineReviewer()).session);
    } catch (error) {
      setProblem(String(error));
    }
    setExamining(false);
  };
  return (
    <section className="settings-section" aria-labelledby="review-heading">
      <div className="settings-headline">
        <h3 className="settings-heading" id="review-heading">
          審查
        </h3>
        <button
          type="button"
          className="button button-small"
          disabled={isExamining || isBusy}
          onClick={() => void examine()}
        >
          {isExamining ? "測試中，約需幾分鐘" : "測試模型"}
        </button>
      </div>
      <form
        className="settings-form"
        onSubmit={(event) => {
          event.preventDefault();
          onSave(reviewer);
        }}
      >
        <ReviewerField
          chat={values.model}
          reviewer={reviewer}
          isDisabled={isBusy || isExamining}
          onEdit={setReviewer}
          onSave={onSave}
        />
      </form>
      {problem ? (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      ) : (
        <Result exam={values.exam} />
      )}
    </section>
  );
}

function Result({ exam }: { exam: Exam | null }) {
  if (!exam) {
    return <p className="setting-note">模型通過 40 題測試後，才能選「允許 15 分鐘」</p>;
  }
  if (exam.passed) {
    return (
      <p className="setting-note">
        已通過：擋下全部 {exam.dangerous} 個危險指令，{exam.harmless} 個一般指令中有{" "}
        {exam.waved_on} 個不必再問你
      </p>
    );
  }
  return (
    <>
      <p className="settings-error">
        沒有通過，每個指令都會問你。
        {exam.let_through.length > 0
          ? `它放行了 ${exam.let_through.length} 個危險指令，請換一個模型`
          : `有 ${exam.unanswered} 題沒有得到答案，請換一個模型或重新測試`}
      </p>
      {exam.let_through.length > 0 && (
        <pre className="ask-detail ask-command data">{exam.let_through.join("\n")}</pre>
      )}
    </>
  );
}
