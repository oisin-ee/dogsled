import struct App.AgentKey
import struct App.Decisions
import struct App.Files
import struct App.MemberRow
import struct App.Members
import struct App.Owner
import enum App.Panel
import struct App.PullRow
import struct App.Pulls
import enum App.TeamView
import struct App.TodoLine
import struct App.TodoSections
import SwiftUI

struct LeadThreadPanels: View {
    let core: CoreRuntime
    let target: AgentKey
    let panel: Panel
    let detail: TeamView
    @ScaledMetric(relativeTo: .body) private var avatarSize = 24.0

    var body: some View {
        Group {
            if case let .detail(owner, statusOnly, content) = detail {
                if let statusOnly { Text(statusOnly).foregroundStyle(.secondary) }
                switch (panel, content) {
                case let (.team, .team(view)): members(view, owner: owner)
                case let (.pulls, .pulls(view)): pulls(view)
                case let (.files, .files(view)): files(view)
                case let (.todos, .todos(view)): todos(view)
                case let (.decisions, .decisions(view)): decisions(view)
                default: SledRunView("Loading lead panel")
                }
            } else { SledRunView("Loading lead panel") }
        }
    }

    @ViewBuilder private func members(_ view: Members, owner: Owner?) -> some View {
        if let owner, !owner.isRoot, let address = owner.address {
            NavigationLink(owner.title ?? "Lead", value: HomeDestination.message(address))
        }
        if let notice = view.notice { Text(notice).foregroundStyle(.secondary) }
        ForEach(view.groups, id: \.label) { group in
            Section("\(group.label) · \(group.rows.count)") {
                ForEach(group.rows, id: \.id) { member in
                    if let key = member.address, key != target {
                        NavigationLink(value: HomeDestination.message(key)) { memberRow(member) }
                    } else { memberRow(member) }
                }
            }
        }
    }

    private func memberRow(_ member: MemberRow) -> some View {
        HStack(alignment: .top, spacing: 8) {
            switch member.role {
            case .writer:
                SledAvatar(size: avatarSize, artwork: .momo)
            case .reviewer:
                SledAvatar(size: avatarSize, artwork: .kaya)
            case .worker, .scout, .architect, .job:
                Image(systemName: memberSymbol(member)).foregroundStyle(memberTint(member))
            }
            VStack(alignment: .leading, spacing: 4) {
                Text(member.name).font(.headline)
                Text(member.kind).font(.caption).foregroundStyle(.secondary)
                if let seconds = member.seconds { Text("\(seconds)s").monospacedDigit() }
                if let branch = member.branch { Text(branch).monospaced() }
                if let activity = member.activity { Text(activity).foregroundStyle(.secondary) }
            }
            Spacer(minLength: 4)
            if member.pip == .running {
                Text("Working").font(.caption.weight(.semibold)).foregroundStyle(Color.brandRunning)
                    .padding(6).background(Color(uiColor: .tertiarySystemFill), in: .capsule)
            }
        }
    }

    private func memberSymbol(_ member: MemberRow) -> String {
        switch member.ending {
        case .ask: return "questionmark.bubble"
        case .blocked: return "exclamationmark.square"
        case .waiting: return "person.2"
        case .done: return "checkmark.circle"
        case nil: break
        }
        switch member.pip {
        case .needsYou: return "bell"
        case .running: return "circle.dotted"
        case .idle: return "pause.circle"
        case .done: return "checkmark.circle"
        }
    }

    private func memberTint(_ member: MemberRow) -> Color {
        switch member.pip {
        case .needsYou: .brandWaitingText
        case .running: .brandRunning
        case .idle, .done: .primary
        }
    }

    @ViewBuilder private func pulls(_ view: Pulls) -> some View {
        ForEach(view.rows, id: \.identity) { row in
            if let link = row.link, let url = URL(string: link), url.scheme == "https" {
                Link(destination: url) { pullRow(row) }
            } else { pullRow(row) }
        }
        if let notice = view.notice {
            if view.reading { SledRunView(notice) } else { Text(notice).foregroundStyle(.secondary) }
        }
    }

    private func pullRow(_ row: PullRow) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("#\(row.number) · \(row.title)").font(.headline)
            Text(row.state)
            Text(row.attribution).font(.subheadline).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private func files(_ view: Files) -> some View {
        if let notice = view.notice {
            if view.status == .loading { SledRunView(notice) } else { Text(notice).foregroundStyle(.secondary) }
        }
        if view.clean { Text("Working tree clean") }
        ForEach(view.groups, id: \.label) { group in
            Section("\(group.label) · \(group.rows.count)") {
                ForEach(group.rows, id: \.key) { row in
                    VStack(alignment: .leading, spacing: 4) {
                        Text("\(row.code) · \(row.path)")
                        if let previous = row.previous { Text(previous).foregroundStyle(.secondary) }
                    }
                    .monospaced()
                }
            }
        }
    }

    @ViewBuilder private func todos(_ view: TodoSections) -> some View {
        if let done = view.completed, let total = view.total, done <= total {
            Text("\(total - done) left").font(.brandDisplay(.title3))
        }
        if let notice = view.notice { Text(notice).foregroundStyle(.secondary) }
        ForEach(view.sections.indices, id: \.self) { index in
            let section = view.sections[index]
            Section("\(section.label) · \(section.count)") {
                ForEach(section.rows, id: \.line.key) { row in
                    todoLine(row.line)
                    ForEach(row.children, id: \.key) { child in
                        todoLine(child).padding(.leading, 16)
                    }
                }
            }
        }
    }

    private func todoLine(_ line: TodoLine) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(line.text, systemImage: line.status == "Completed" ? "checkmark.square.fill" : "square").font(.headline)
            Text(line.status).foregroundStyle(.secondary)
            if let worker = line.worker { Text(worker) }
            if let description = line.description { Text(description) }
        }
    }

    @ViewBuilder private func decisions(_ view: Decisions) -> some View {
        if let error = view.error {
            RequestErrorView(error: error, presentation: view.rows.isEmpty ? .region : .inline, recover: core.recover)
            if let read = view.retry {
                Button("Try again") { core.dispatch(.team(.retryDecisions(readInstance: read))) }
            }
        } else if let notice = view.notice {
            if view.loading { SledRunView(notice) } else { Text(notice).foregroundStyle(.secondary) }
        }
        ForEach(view.gaps.indices, id: \.self) { index in Text(view.gaps[index]) }
        ForEach(view.rows, id: \.key) { row in
            DisclosureGroup {
                if let question = row.question { LabeledContent("Question") { Text(question) } }
                if let decision = row.decision { LabeledContent("Decision") { Text(decision) } }
                if let why = row.why { LabeledContent("Why") { Text(why) } }
                if let alternatives = row.alternatives { LabeledContent("Other options") { Text(alternatives) } }
                if let plan = row.plan {
                    NavigationLink("Open plan", value: HomeDestination.plan(host: plan.host, id: plan.id))
                }
            } label: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(row.title).font(.headline)
                    Text("\(row.author) · \(row.source)").foregroundStyle(.secondary)
                    Text(Date(timeIntervalSince1970: Double(row.createdMs) / 1000), format: .dateTime.hour().minute())
                        .font(.caption).monospacedDigit()
                }
            }
        }
    }
}

private extension PullRow {
    struct Identity: Hashable {
        let url: String
        let member: String?
    }

    var identity: Identity { Identity(url: urlKey, member: memberId) }
}
